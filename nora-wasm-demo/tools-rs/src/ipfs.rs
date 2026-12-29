//! publish-ipfs — add files to the public Cloudflare IPFS Worker as raw CIDv1
//! sha2-256 blocks, deploy once, verify each CID, and optionally PUT the same
//! bytes to nora raw (`<nora-base>/raw/<prefix>/<rel>`).

use super::*;
use std::collections::BTreeMap;
use std::time::Instant;

const IPFS_ROOT: &str = "/mnt/data3/kant/ipfs-public";
const IPFS_PUBLIC_BASE: &str = "https://ipfs-public.jmikedupont2.workers.dev/ipfs/";
const NORA_RAW_BASE: &str = "https://solana.solfunmeme.com/nora/raw/";
const MAX_BLOCK: usize = 25 * 1024 * 1024;
const UA: &str = "publish-ipfs-public-files/1.0";
const PUB_PREFIX: &str = "[publish-ipfs]";

fn verify_cid(url: &str, sha: &str, bytes: usize) -> bool {
    for _ in 0..20 {
        let (status, hdr) = curl_head(url, UA);
        if status == 200 {
            let sha_ok = hdr.get("x-ipfs-sha256").map(|v| v.eq_ignore_ascii_case(sha)).unwrap_or(false);
            let len_ok = match hdr.get("content-length") {
                Some(v) => v.trim().parse::<usize>().map(|n| n == bytes).unwrap_or(false),
                None => true,
            };
            if sha_ok && len_ok {
                return true;
            }
        }
        thread::sleep(Duration::from_secs(3));
    }
    match curl_get(url) {
        Ok(body) => body.len() == bytes && sha256_hex(&body) == sha,
        Err(_) => false,
    }
}

fn nora_put(base: &str, key: &str, data: &[u8]) -> u16 {
    let url = format!("{}/raw/{key}", base.trim_end_matches('/'));
    curl_method("PUT", &url, Some(data), UA, 120).0
}

fn nora_get(base: &str, key: &str) -> Option<Vec<u8>> {
    curl_get(&format!("{}/raw/{key}", base.trim_end_matches('/'))).ok()
}

pub fn cmd_publish_ipfs(args: &[String]) -> Result<(), String> {
    let root = opt(args, "--root").unwrap_or_else(|| ".".to_string());
    let coll = opt(args, "--coll").unwrap_or_else(|| "nora-wasm".to_string());
    let nora_prefix = opt(args, "--nora-prefix").unwrap_or_default();
    let nora_base = opt(args, "--nora-base").unwrap_or_else(|| "http://127.0.0.1:4000".to_string());
    let dry = has(args, "--dry");
    let no_deploy = has(args, "--no-deploy");
    let skip_verify = has(args, "--skip-verify");

    let mut files: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if matches!(a.as_str(), "--root" | "--coll" | "--nora-prefix" | "--nora-base") {
            i += 2;
            continue;
        }
        if a.starts_with("--") {
            i += 1;
            continue;
        }
        files.push(a.clone());
        i += 1;
    }
    if files.is_empty() {
        return Err("publish-ipfs needs at least one FILE".to_string());
    }

    let root_path = PathBuf::from(&root);
    let files_dir = PathBuf::from(IPFS_ROOT).join("files");
    let cf_dir = PathBuf::from(IPFS_ROOT).join("cf");
    let assets_dir = cf_dir.join("assets").join("files");
    let manifest_path = cf_dir.join("assets").join("manifest.json");
    let tsv_path = PathBuf::from(IPFS_ROOT).join("public.tsv");

    let mut rows: Vec<(String, String, usize, String)> = Vec::new(); // rel, cid, bytes, sha
    for rel in &files {
        let p = root_path.join(rel);
        let data = fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        if data.len() > MAX_BLOCK {
            return Err(format!("{} is {} bytes (max {MAX_BLOCK})", p.display(), data.len()));
        }
        let sha = sha256_hex(&data);
        let cid = raw_cid(&data);
        println!("{PUB_PREFIX} {rel}: {} bytes -> {cid}", data.len());
        rows.push((rel.clone(), cid, data.len(), sha));
    }

    if dry {
        let mut out = Map::new();
        for (rel, cid, bytes, sha) in &rows {
            out.insert(rel.clone(), json!({"bytes": bytes, "sha256": sha, "cid": cid}));
        }
        println!("{}", serde_json::to_string_pretty(&Value::Object(out)).unwrap());
        return Ok(());
    }

    let stamp = now_iso();
    let mut manifest: Map<String, Value> = match fs::read(&manifest_path) {
        Ok(b) => serde_json::from_slice::<Value>(&b)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default(),
        Err(_) => Map::new(),
    };
    let mut tsv = fs::read_to_string(&tsv_path).unwrap_or_default();
    for (rel, cid, bytes, sha) in &rows {
        let data = fs::read(root_path.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        for dir in [&files_dir, &assets_dir] {
            let p = dir.join(cid);
            let need = match fs::read(&p) {
                Ok(old) => sha256_hex(&old) != *sha,
                Err(_) => true,
            };
            if need {
                write_atomic(&p, &data)?;
            }
        }
        let mut obj = Map::new();
        obj.insert("bytes".to_string(), json!(bytes));
        obj.insert("sha256".to_string(), json!(sha));
        obj.insert("type".to_string(), json!(mime_for(rel)));
        manifest.insert(cid.clone(), Value::Object(obj));
        if !tsv.contains(&format!("{cid}\t")) {
            tsv.push_str(&format!(
                "{cid}\t{bytes}\t{sha}\t{rel}\t{coll}\t0\t{}\t{stamp}\t{stamp}\n",
                mime_for(rel)
            ));
        }
    }
    write_atomic(&manifest_path, serde_json::to_string(&Value::Object(manifest)).unwrap().as_bytes())?;
    write_atomic(&tsv_path, tsv.as_bytes())?;
    println!("{PUB_PREFIX} wrote manifest ({} entries) and public.tsv", rows.len());

    let mut version: Option<String> = None;
    if !no_deploy {
        let (token, account) = cloudflare_creds()?;
        let wrangler = find_wrangler().ok_or_else(|| "wrangler not found".to_string())?;
        let t0 = Instant::now();
        let out = Command::new(&wrangler)
            .args(["deploy", "--config", "wrangler.toml"])
            .current_dir(&cf_dir)
            .env("CLOUDFLARE_API_TOKEN", &token)
            .env("CLOUDFLARE_ACCOUNT_ID", &account)
            .output()
            .map_err(|e| format!("wrangler: {e}"))?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if !out.status.success() {
            return Err(format!("wrangler deploy failed:\n{}", text.chars().rev().take(3000).collect::<String>().chars().rev().collect::<String>()));
        }
        let v = text
            .lines()
            .find(|l| l.trim_start().starts_with("Current Version ID:"))
            .and_then(|l| l.split_whitespace().last())
            .map(|s| s.to_string());
        println!(
            "{PUB_PREFIX} cf deploy ok in {:.1}s version={:?}",
            t0.elapsed().as_secs_f64(),
            v
        );
        version = v;
    }

    if !skip_verify {
        let mut bad: Vec<String> = Vec::new();
        for (_, cid, bytes, sha) in &rows {
            let url = format!("{IPFS_PUBLIC_BASE}{cid}");
            if verify_cid(&url, sha, *bytes) {
                println!("{PUB_PREFIX} ok {url} (sha256 {sha})");
            } else {
                bad.push(url);
            }
        }
        if !bad.is_empty() {
            return Err(format!("HEAD verify failed for: {}", bad.join(" ")));
        }
        println!("{PUB_PREFIX} {}/{} CID(s) verified via HEAD", rows.len(), rows.len());
    }

    let mut prefix = nora_prefix.trim_matches('/').to_string();
    let mut out = BTreeMap::new();
    for (rel, cid, bytes, sha) in &rows {
        let mut entry = Map::new();
        entry.insert("bytes".to_string(), json!(bytes));
        entry.insert("sha256".to_string(), json!(sha));
        entry.insert("cid".to_string(), json!(cid));
        entry.insert("ipfs_public".to_string(), json!(format!("{IPFS_PUBLIC_BASE}{cid}")));
        if !prefix.is_empty() {
            if !prefix.ends_with('/') {
                prefix.push('/');
            }
            let key = format!("{prefix}{rel}");
            let mut code = nora_put(&nora_base, &key, &fs::read(root_path.join(rel)).map_err(|e| format!("{rel}: {e}"))?);
            if code == 409 {
                match nora_get(&nora_base, &key) {
                    Some(old) if sha256_hex(&old) == *sha => code = 200,
                    _ => {
                        let _ = curl_method("DELETE", &format!("{}/raw/{key}", nora_base.trim_end_matches('/')), None, UA, 60);
                        code = nora_put(&nora_base, &key, &fs::read(root_path.join(rel)).map_err(|e| format!("{rel}: {e}"))?);
                    }
                }
            }
            if !matches!(code, 200 | 201 | 204) {
                return Err(format!("nora PUT {key} failed with {code}"));
            }
            match nora_get(&nora_base, &key) {
                Some(back) if sha256_hex(&back) == *sha => {}
                _ => return Err(format!("nora readback mismatch for {key}")),
            }
            entry.insert("nora_key".to_string(), json!(key));
            entry.insert("nora".to_string(), json!(format!("{}/raw/{key}", nora_base.trim_end_matches('/'))));
            entry.insert("nora_local".to_string(), json!(format!("{NORA_RAW_BASE}{key}")));
        }
        out.insert(rel.clone(), Value::Object(entry));
    }
    if let Some(v) = version {
        println!("{PUB_PREFIX} cf_version {v}");
    }
    println!("{}", serde_json::to_string_pretty(&json!(out)).unwrap());
    Ok(())
}
