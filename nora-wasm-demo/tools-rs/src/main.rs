//! nora-site-tools — deploy static sites to Cloudflare Workers, publish Cargo
//! packages to a static sparse registry, and mesh several sites into one page.
//!
//! Subcommands:
//!   deploy --site DIR --name WORKER [--no-verify]
//!   publish-crate --site DIR --crate FILE [--base-url URL]
//!   mesh --sites URL [URL ...] --out DIR [--title TITLE]

mod build_site;
mod ipfs;
mod publish_site;
mod raw;

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEFAULT_REGISTRY: &str = "/mnt/data1/kant/pastebin/.sops/registry.sops.yaml";

fn usage() -> String {
    "nora-site-tools — static sites, Cargo packages and a site mesh on Cloudflare Workers

  deploy --site DIR --name WORKER [--no-verify]
      deploy a static site directory to its own Cloudflare Worker, then read
      every file back and compare sha256

  publish-crate --site DIR --crate FILE.crate [--base-url URL]
      add a .crate to a static site's Cargo sparse registry (download file,
      index line, cargo/index/config.json)

  mesh --sites URL [URL ...] --out DIR [--title TITLE]
      read artifacts.json from each site, dedupe by sha256, write
      mesh.json + index.html + _headers

  build-site [--site-dir DIR]
      rebuild the NORA site data: data/published.json, artifacts.json,
      manifest.json, about.html, index.html, cargo registry, health

  publish-site [--site-dir DIR] [--slug SLUG] [--timeout 300]
      rsync the site to the microsite root, queue the publish job, wait for
      it, then check every file sha256 on the microsite URL

  publish-ipfs --root DIR [--coll NAME] [--nora-prefix PREFIX] [--dry]
               [--no-deploy] [--skip-verify] FILE...
      add files to the public Cloudflare IPFS Worker as raw CIDv1 blocks,
      deploy once, verify each CID, optionally PUT to nora raw

  publish-nora-raw FILE --prefix PREFIX [--chunk-mi 64] [--base URL]
                       [--public-base URL] [--dry]
      split a large file into nora raw chunks plus a chunk list JSON

Cloudflare credentials come from CLOUDFLARE_API_TOKEN / CLOUDFLARE_ACCOUNT_ID
or, if unset, from the sops registry
(KANT_SOPS_REGISTRY, default /mnt/data1/kant/pastebin/.sops/registry.sops.yaml;
SOPS_AGE_KEY_FILE, default ~/.config/sops/age/keys.txt).
"
    .to_string()
}

fn die(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1);
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

fn base32_nopad(data: &[u8]) -> String {
    const A: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::new();
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in data {
        buffer = (buffer << 8) | *byte as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(A[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(A[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// Raw CIDv1 (0x55) sha2-256, base32 lowercase, like publish-ipfs-public-files.
fn raw_cid(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut block = vec![0x01u8, 0x55, 0x12, 0x20];
    block.extend_from_slice(&digest);
    format!("b{}", base32_nopad(&block))
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let parent = path.parent().unwrap_or(Path::new("."));
    if !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = parent.join(format!("{name}.tmp-{}", std::process::id()));
    fs::write(&tmp, data).map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

fn mime_for(rel: &str) -> &'static str {
    let low = rel.to_lowercase();
    if low.ends_with(".html") || low.ends_with(".htm") {
        return "text/html; charset=utf-8";
    }
    if low.ends_with(".js") || low.ends_with(".mjs") {
        return "text/javascript; charset=utf-8";
    }
    if low.ends_with(".json") {
        return "application/json";
    }
    if low.ends_with(".wasm") {
        return "application/wasm";
    }
    if low.ends_with(".css") || low.ends_with(".txt") || low.ends_with(".md") || low.ends_with(".py") || low.ends_with(".sh") {
        return "text/plain; charset=utf-8";
    }
    "application/octet-stream"
}

/// curl with a method and optional request body; returns (HTTP status, body).
fn curl_method(method: &str, url: &str, body: Option<&[u8]>, ua: &str, timeout: u64) -> (u16, Vec<u8>) {
    use std::io::Write;
    use std::process::Stdio;
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "-X", method, "--max-time", &timeout.to_string(), "-A", ua, "-w", "\n%{http_code}"]);
    if body.is_some() {
        cmd.args(["--data-binary", "@-"]);
    }
    cmd.arg(url);
    let mut child = match cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
        Ok(c) => c,
        Err(_) => return (0, Vec::new()),
    };
    if let Some(data) = body {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(data);
        }
    }
    let out = match child.wait_with_output() {
        Ok(o) => o,
        Err(_) => return (0, Vec::new()),
    };
    let stdout = out.stdout;
    if let Some(pos) = stdout.iter().rposition(|&b| b == b'\n') {
        let code = String::from_utf8_lossy(&stdout[pos + 1..]).trim().parse::<u16>().unwrap_or(0);
        (code, stdout[..pos].to_vec())
    } else {
        (0, stdout)
    }
}

/// HEAD request; returns (status, headers with lowercase names).
fn curl_head(url: &str, ua: &str) -> (u16, BTreeMap<String, String>) {
    let out = Command::new("curl")
        .args(["-sS", "-I", "--max-time", "60", "-A", ua, url])
        .output();
    let mut hdr = BTreeMap::new();
    let stdout = match out {
        Ok(o) => o.stdout,
        Err(_) => return (0, hdr),
    };
    let text = String::from_utf8_lossy(&stdout);
    let mut status = 0u16;
    for (i, line) in text.lines().enumerate() {
        if i == 0 {
            status = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        } else if let Some((k, v)) = line.split_once(':') {
            hdr.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    (status, hdr)
}

fn now_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // days since 1970-01-01 -> civil date (Howard Hinnant's algorithm)
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mth = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if mth <= 2 { y + 1 } else { y };
    format!("{year:04}-{mth:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

fn opt(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn write_file(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, data).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn sops_extract(expr: &str) -> Result<String, String> {
    let age_key = env::var("SOPS_AGE_KEY_FILE")
        .unwrap_or_else(|_| format!("{}/.config/sops/age/keys.txt", env::var("HOME").unwrap_or_default()));
    let registry = env::var("KANT_SOPS_REGISTRY").unwrap_or_else(|_| DEFAULT_REGISTRY.to_string());
    let out = Command::new("sops")
        .args(["-d", "--extract", expr, &registry])
        .env("SOPS_AGE_KEY_FILE", age_key)
        .output()
        .map_err(|e| format!("sops: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let tail: String = msg.chars().rev().take(300).collect::<String>().chars().rev().collect();
        return Err(format!("sops extract {expr} failed: {tail}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn cloudflare_creds() -> Result<(String, String), String> {
    let mut token = env::var("CLOUDFLARE_API_TOKEN").unwrap_or_default().trim().to_string();
    let mut account = env::var("CLOUDFLARE_ACCOUNT_ID").unwrap_or_default().trim().to_string();
    if token.is_empty() {
        token = sops_extract(r#"["cloudflare"]["api_token"]"#)?;
    }
    if account.is_empty() {
        account = sops_extract(r#"["cloudflare"]["account_id"]"#)?;
    }
    if token.is_empty() || account.is_empty() {
        return Err("missing CLOUDFLARE_API_TOKEN or CLOUDFLARE_ACCOUNT_ID".to_string());
    }
    Ok((token, account))
}

fn find_wrangler() -> Option<String> {
    if Command::new("wrangler").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false) {
        return Some("wrangler".to_string());
    }
    let home = env::var("HOME").unwrap_or_default();
    let p = format!("{home}/.nix-profile/bin/wrangler");
    if Path::new(&p).is_file() {
        return Some(p);
    }
    None
}

fn curl_get(url: &str) -> Result<Vec<u8>, String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "60", "-A", "nora-site-tools/1.0", url])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() { format!("curl failed for {url}") } else { err });
    }
    Ok(out.stdout)
}

fn curl_status(url: &str) -> (u16, Vec<u8>) {
    let out = Command::new("curl")
        .args(["-sSL", "--max-time", "60", "-A", "nora-site-tools/1.0", "-w", "\n%{http_code}", url])
        .output();
    match out {
        Ok(o) => {
            let stdout = o.stdout;
            if let Some(pos) = stdout.iter().rposition(|&b| b == b'\n') {
                let code = String::from_utf8_lossy(&stdout[pos + 1..]).trim().parse::<u16>().unwrap_or(0);
                (code, stdout[..pos].to_vec())
            } else {
                (0, stdout)
            }
        }
        Err(_) => (0, Vec::new()),
    }
}

fn is_skipped_name(name: &str) -> bool {
    matches!(name, "_headers" | "_redirects" | "_routes.json" | "_worker.js" | ".DS_Store")
        || name.ends_with(".log")
        || name.ends_with(".receipt.json")
}

fn site_files(site: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if name == ".git" || name == "__pycache__" {
                    continue;
                }
                walk(root, &p, out)?;
            } else if p.is_file() {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                if rel == ".DS_Store" || rel.ends_with(".DS_Store") || is_skipped_name(&name) {
                    continue;
                }
                out.push((rel, p));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(site, site, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn copy_site(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if name == ".git" || name == "__pycache__" {
                continue;
            }
            copy_site(&p, &dst.join(&name))?;
        } else if p.is_file() && name != ".DS_Store" {
            fs::copy(&p, dst.join(&name)).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    Ok(())
}

fn cmd_deploy(args: &[String]) -> Result<(), String> {
    let site = PathBuf::from(opt(args, "--site").ok_or("deploy needs --site DIR")?);
    let name = opt(args, "--name")
        .ok_or("deploy needs --name WORKER")?
        .trim()
        .to_lowercase();
    let no_verify = has(args, "--no-verify");
    let site = fs::canonicalize(&site).map_err(|e| format!("{}: {e}", site.display()))?;
    if !site.join("index.html").is_file() {
        return Err(format!("{}: index.html not found", site.display()));
    }
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err(format!("bad Worker name: {name:?}"));
    }
    let (token, account) = cloudflare_creds()?;
    let wrangler = find_wrangler().ok_or("wrangler not on PATH")?;

    let files = site_files(&site)?;
    let parent = site.parent().unwrap_or(Path::new("."));
    let work = parent.join(format!(".{name}-cf-{}", std::process::id()));
    let result = (|| -> Result<Value, String> {
        copy_site(&site, &work.join("site"))?;
        write_file(
            &work.join("wrangler.toml"),
            format!(
                "name = \"{name}\"\naccount_id = \"{account}\"\ncompatibility_date = \"2026-12-28\"\nworkers_dev = true\n\n[assets]\ndirectory = \"./site\"\n"
            )
            .as_bytes(),
        )?;
        let t0 = std::time::Instant::now();
        let out = Command::new(&wrangler)
            .arg("deploy")
            .current_dir(&work)
            .env("CLOUDFLARE_API_TOKEN", &token)
            .env("CLOUDFLARE_ACCOUNT_ID", &account)
            .output()
            .map_err(|e| format!("wrangler: {e}"))?;
        let mut text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        for secret in [&token, &account] {
            if !secret.is_empty() {
                text = text.replace(secret, "<redacted>");
            }
        }
        if !out.status.success() {
            let tail: String = text.lines().rev().take(20).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
            return Err(format!("wrangler deploy failed:\n{tail}"));
        }
        let mut version = String::new();
        let mut url = String::new();
        for line in text.lines() {
            if let Some((_, v)) = line.split_once("Current Version ID:") {
                version = v.trim().split_whitespace().next().unwrap_or("").to_string();
            }
            let s = line.trim();
            if url.is_empty() && s.starts_with("https://") && s.contains(".workers.dev") {
                url = s.trim_end_matches('/').to_string() + "/";
            }
        }
        if url.is_empty() {
            url = format!("https://{name}.workers.dev/");
        }
        let deploy_seconds = (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0;

        let mut receipt = Map::new();
        receipt.insert("ok".into(), json!(true));
        receipt.insert("worker".into(), json!(name));
        receipt.insert("url".into(), json!(url));
        receipt.insert("version".into(), json!(version));
        receipt.insert("files".into(), json!(files.len()));
        receipt.insert("deploy_seconds".into(), json!(deploy_seconds));
        if !no_verify {
            let mut bad = Vec::new();
            for (rel, path) in &files {
                let want = sha256_hex(&read_file(path)?);
                let full = if rel == "index.html" { url.clone() } else { format!("{}{}", url.trim_end_matches('/'), format!("/{rel}")) };
                let mut ok = false;
                let mut last = String::new();
                for _ in 0..20 {
                    let (code, body) = curl_status(&full);
                    last = format!("HTTP {code} bytes {}", body.len());
                    if code == 200 && sha256_hex(&body) == want {
                        ok = true;
                        break;
                    }
                    thread::sleep(Duration::from_secs(2));
                }
                eprintln!("{} {}{}", if ok { "ok  " } else { "FAIL" }, rel, if ok { String::new() } else { format!(" ({last})") });
                if !ok {
                    bad.push(rel.clone());
                }
            }
            receipt.insert("verified_files".into(), json!(files.len() - bad.len()));
            receipt.insert("total_files".into(), json!(files.len()));
            receipt.insert("verified".into(), json!(bad.is_empty()));
            receipt.insert("bad".into(), json!(bad));
            if !bad.is_empty() {
                receipt.insert("ok".into(), json!(false));
            }
        }
        receipt.insert("generated".into(), json!(now_iso()));
        Ok(Value::Object(receipt))
    })();
    let _ = fs::remove_dir_all(&work);
    let value = result?;
    println!("{}", serde_json::to_string_pretty(&value).unwrap());
    if value.get("ok") == Some(&json!(false)) {
        std::process::exit(1);
    }
    Ok(())
}

fn index_relpath(name: &str) -> PathBuf {
    let low = name.to_lowercase();
    let chars: Vec<char> = low.chars().collect();
    match chars.len() {
        0 => PathBuf::from(low),
        1 => PathBuf::from("1").join(&low),
        2 => PathBuf::from("2").join(&low),
        3 => PathBuf::from("3").join(chars[0].to_string()).join(&low),
        _ => {
            let a: String = chars[0..2].iter().collect();
            let b: String = chars[2..4].iter().collect();
            PathBuf::from(a).join(b).join(&low)
        }
    }
}

fn deps_from(doc: &toml::Value, target: Option<&str>) -> Vec<Value> {
    let table = match target {
        Some(t) => doc
            .get("target")
            .and_then(|v| v.get(t))
            .and_then(|v| v.get("dependencies")),
        None => doc.get("dependencies"),
    };
    let mut out = Vec::new();
    let mut items: Vec<(String, toml::Value)> = Vec::new();
    match table {
        Some(toml::Value::Table(map)) => {
            for (k, v) in map {
                items.push((k.clone(), v.clone()));
            }
        }
        Some(toml::Value::Array(list)) => {
            for v in list {
                if let Some(n) = v.get("name").and_then(|n| n.as_str()) {
                    items.push((n.to_string(), v.clone()));
                }
            }
        }
        _ => {}
    }
    for (name, spec) in items {
        let mut s = spec;
        if let toml::Value::String(ver) = &s {
            let mut m = toml::map::Map::new();
            m.insert("version".to_string(), toml::Value::String(ver.clone()));
            s = toml::Value::Table(m);
        }
        let get_str = |key: &str| s.get(key).and_then(|v| v.as_str()).map(|v| v.to_string());
        let req = get_str("version").or_else(|| get_str("req")).unwrap_or_else(|| "*".to_string());
        let features: Vec<String> = s
            .get("features")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let optional = s.get("optional").and_then(|v| v.as_bool()).unwrap_or(false);
        let default_features = s.get("default-features").and_then(|v| v.as_bool()).unwrap_or(true);
        let package = get_str("package");
        out.push(json!({
            "name": name,
            "req": req,
            "features": features,
            "optional": optional,
            "default_features": default_features,
            "target": target,
            "kind": "normal",
            "registry": Value::Null,
            "package": package,
        }));
    }
    out
}

fn cmd_publish_crate(args: &[String]) -> Result<(), String> {
    let site = PathBuf::from(opt(args, "--site").ok_or("publish-crate needs --site DIR")?);
    let crate_path = PathBuf::from(opt(args, "--crate").ok_or("publish-crate needs --crate FILE.crate")?);
    let base_url = opt(args, "--base-url");
    let site = fs::canonicalize(&site).map_err(|e| format!("{}: {e}", site.display()))?;
    if !crate_path.is_file() {
        return Err(format!("{}: not a file", crate_path.display()));
    }
    let data = read_file(&crate_path)?;
    let cksum = sha256_hex(&data);

    let decoder = flate2::read::GzDecoder::new(&data[..]);
    let mut archive = tar::Archive::new(decoder);
    let mut cargo_toml: Option<String> = None;
    for entry in archive.entries().map_err(|e| format!("crate: {e}"))? {
        let mut entry = entry.map_err(|e| format!("crate: {e}"))?;
        let path = entry.path().map_err(|e| format!("crate: {e}"))?.to_string_lossy().to_string();
        let parts: Vec<&str> = path.split('/').collect();
        if parts.len() == 2 && parts[1] == "Cargo.toml" {
            let mut s = String::new();
            entry.read_to_string(&mut s).map_err(|e| format!("crate: {e}"))?;
            cargo_toml = Some(s);
            break;
        }
    }
    let text = cargo_toml.ok_or("Cargo.toml not found inside the .crate")?;
    let doc: toml::Value = toml::from_str(&text).map_err(|e| format!("Cargo.toml: {e}"))?;
    let pkg = doc.get("package").ok_or("Cargo.toml has no package table")?;
    let name = pkg.get("name").and_then(|v| v.as_str()).ok_or("Cargo.toml has no package.name")?.to_string();
    let vers = pkg.get("version").and_then(|v| v.as_str()).ok_or("Cargo.toml has no package.version")?.to_string();

    let mut deps = deps_from(&doc, None);
    if let Some(toml::Value::Table(targets)) = doc.get("target") {
        for (t, _) in targets {
            deps.extend(deps_from(&doc, Some(t)));
        }
    }
    let mut features = Map::new();
    if let Some(toml::Value::Table(f)) = doc.get("features") {
        for (k, v) in f {
            let arr: Vec<String> = v
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            features.insert(k.clone(), json!(arr));
        }
    }
    let links = pkg.get("links").and_then(|v| v.as_str()).map(|s| json!(s)).unwrap_or(Value::Null);
    let entry = json!({
        "name": name,
        "vers": vers,
        "deps": deps,
        "cksum": cksum,
        "features": Value::Object(features),
        "links": links,
        "yanked": false,
    });

    let download_rel = format!("cargo/api/v1/crates/{name}/{vers}/download");
    write_file(&site.join(&download_rel), &data)?;

    let index_rel = format!("cargo/index/{}", index_relpath(&name).to_string_lossy().replace('\\', "/"));
    let index_path = site.join(&index_rel);
    let mut lines: Vec<String> = Vec::new();
    if let Ok(existing) = fs::read_to_string(&index_path) {
        for line in existing.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(line) {
                Ok(old) => {
                    if old.get("vers").and_then(|v| v.as_str()) != Some(vers.as_str()) {
                        lines.push(serde_json::to_string(&old).unwrap());
                    }
                }
                Err(_) => {}
            }
        }
    }
    lines.push(serde_json::to_string(&entry).unwrap());
    lines.sort();
    write_file(&index_path, format!("{}\n", lines.join("\n")).as_bytes())?;

    let config_path = site.join("cargo/index/config.json");
    if let Some(base) = base_url {
        let base = base.trim_end_matches('/');
        let config = json!({"dl": format!("{base}/cargo/api/v1/crates"), "api": format!("{base}/cargo")});
        write_file(&config_path, format!("{}\n", serde_json::to_string_pretty(&config).unwrap()).as_bytes())?;
    } else if !config_path.is_file() {
        return Err("cargo/index/config.json missing: pass --base-url".to_string());
    }
    let config: Value = serde_json::from_str(&fs::read_to_string(&config_path).map_err(|e| e.to_string())?).unwrap_or(Value::Null);

    let out = json!({
        "ok": true,
        "name": name,
        "vers": vers,
        "cksum": cksum,
        "bytes": data.len(),
        "index": index_rel,
        "download": download_rel,
        "config": config,
    });
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
    Ok(())
}

struct FileInfo {
    name: String,
    role: String,
    bytes: u64,
    sha256: String,
    cid: String,
    links: BTreeMap<String, String>,
}

struct SiteInfo {
    url: String,
    name: String,
    label: String,
    version: String,
    repo: String,
    published: String,
    files: Vec<FileInfo>,
}

struct Artifact {
    name: String,
    bytes: u64,
    sha256: String,
    cid: String,
    sites: Vec<String>,
    links: BTreeMap<String, String>,
}

fn split_url(url: &str) -> (String, String) {
    let rest = url.splitn(2, "://").nth(1).unwrap_or(url);
    match rest.find('/') {
        Some(i) => (rest[..i].to_string(), rest[i..].to_string()),
        None => (rest.to_string(), "/".to_string()),
    }
}

fn esc(v: &str) -> String {
    v.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

fn short(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn render_html(mesh: &Value) -> String {
    let counts = &mesh["counts"];
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str(&format!("<title>{}</title>\n<style>\n", esc(mesh["title"].as_str().unwrap_or(""))));
    out.push_str(
        "body{font:15px/1.5 system-ui,sans-serif;margin:0;padding:24px;max-width:1100px;\
color:#1c1c1c;background:#fafafa}h1{font-size:24px}h2{font-size:19px;margin-top:32px}\
a{color:#0b57d0}code{font-size:13px}table{border-collapse:collapse;width:100%;margin:10px 0}\
th,td{border:1px solid #d0d0d0;padding:6px 8px;text-align:left;vertical-align:top}\
th{background:#eee}td.n{text-align:right;white-space:nowrap}.meta{color:#555}\
.pill{display:inline-block;padding:1px 7px;background:#e8eefc;border-radius:10px;\
font-size:12px;margin-right:4px}\n</style>\n</head>\n<body>\n",
    );
    out.push_str(&format!("<h1>{}</h1>\n", esc(mesh["title"].as_str().unwrap_or(""))));
    out.push_str(&format!(
        "<p class=\"meta\">Generated {}. {} sites, {} site files, {} unique artifacts (same sha256 shown once).</p>\n",
        esc(mesh["generated"].as_str().unwrap_or("")),
        counts["sites"], counts["site_files"], counts["unique_artifacts"]
    ));
    out.push_str("<p>Machine-readable: <a href=\"mesh.json\">mesh.json</a></p>\n");

    out.push_str("<h2>Sites</h2>\n");
    if let Some(sites) = mesh["sites"].as_array() {
        for s in sites {
            let label = s["label"].as_str().unwrap_or("");
            out.push_str("<section>\n");
            out.push_str(&format!(
                "<p><strong><a href=\"{}\">{}</a></strong> <span class=\"meta\">v{} &middot; <code>{}</code></span></p>\n",
                esc(s["url"].as_str().unwrap_or("")),
                esc(label),
                esc(s["version"].as_str().unwrap_or("")),
                esc(s["url"].as_str().unwrap_or("")),
            ));
            if let Some(repo) = s["repo"].as_str() {
                if !repo.is_empty() {
                    out.push_str(&format!(
                        "<p class=\"meta\">repo: <a href=\"{}\">{}</a></p>\n",
                        esc(repo),
                        esc(repo)
                    ));
                }
            }
            out.push_str("<table>\n<tr><th>file</th><th>role</th><th class=\"n\">bytes</th><th>sha256</th><th>links</th></tr>\n");
            if let Some(files) = s["files"].as_array() {
                for f in files {
                    let mut links = Vec::new();
                    if let Some(u) = f["links"]["ipfs"].as_str() {
                        links.push(format!("<a href=\"{}\">ipfs</a>", esc(u)));
                    }
                    if let Some(u) = f["links"]["nora"].as_str() {
                        links.push(format!("<a href=\"{}\">nora</a>", esc(u)));
                    }
                    let link_html = if links.is_empty() { "&mdash;".to_string() } else { links.join(" ") };
                    out.push_str(&format!(
                        "<tr><td><code>{}</code></td><td>{}</td><td class=\"n\">{}</td><td><code title=\"{}\">{}</code></td><td>{}</td></tr>\n",
                        esc(f["name"].as_str().unwrap_or("")),
                        esc(f["role"].as_str().unwrap_or("")),
                        f["bytes"],
                        esc(f["sha256"].as_str().unwrap_or("")),
                        esc(&short(f["sha256"].as_str().unwrap_or(""), 12)),
                        link_html
                    ));
                }
            }
            out.push_str("</table>\n</section>\n");
        }
    }

    out.push_str("<h2>Unique artifacts</h2>\n");
    out.push_str("<table>\n<tr><th>file</th><th class=\"n\">bytes</th><th>sha256</th><th>cid</th><th>sites</th><th>links</th></tr>\n");
    if let Some(arts) = mesh["artifacts"].as_array() {
        for a in arts {
            let mut links = Vec::new();
            if let Some(obj) = a["links"].as_object() {
                for (k, v) in obj {
                    links.push(format!("<a href=\"{}\">{}</a>", esc(v.as_str().unwrap_or("")), esc(k)));
                }
            }
            let link_html = if links.is_empty() { "&mdash;".to_string() } else { links.join(" ") };
            let mut pills = String::new();
            if let Some(sites) = a["sites"].as_array() {
                for s in sites {
                    pills.push_str(&format!("<span class=\"pill\">{}</span>", esc(s.as_str().unwrap_or(""))));
                }
            }
            out.push_str(&format!(
                "<tr><td><code>{}</code></td><td class=\"n\">{}</td><td><code title=\"{}\">{}</code></td><td><code title=\"{}\">{}</code></td><td>{}</td><td>{}</td></tr>\n",
                esc(a["name"].as_str().unwrap_or("")),
                a["bytes"],
                esc(a["sha256"].as_str().unwrap_or("")),
                esc(&short(a["sha256"].as_str().unwrap_or(""), 12)),
                esc(a["cid"].as_str().unwrap_or("")),
                esc(&short(a["cid"].as_str().unwrap_or(""), 16)),
                pills,
                link_html
            ));
        }
    }
    out.push_str("</table>\n</body>\n</html>\n");
    out
}

fn cmd_mesh(args: &[String]) -> Result<(), String> {
    let mut sites_arg: Vec<String> = Vec::new();
    if let Some(i) = args.iter().position(|a| a == "--sites") {
        for a in &args[i + 1..] {
            if a.starts_with("--") {
                break;
            }
            sites_arg.push(a.clone());
        }
    }
    if sites_arg.is_empty() {
        return Err("mesh needs --sites URL [URL ...]".to_string());
    }
    let out = PathBuf::from(opt(args, "--out").ok_or("mesh needs --out DIR")?);
    let title = opt(args, "--title").unwrap_or_else(|| "NORA mesh".to_string());

    let mut sites: Vec<SiteInfo> = Vec::new();
    for raw in &sites_arg {
        let base = format!("{}/", raw.trim_end_matches('/'));
        let body = match curl_get(&format!("{base}artifacts.json")) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("skip {raw}: {e}");
                continue;
            }
        };
        let doc: Value = match serde_json::from_slice(&body) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("skip {raw}: bad artifacts.json: {e}");
                continue;
            }
        };
        let mut files = Vec::new();
        if let Some(list) = doc["files"].as_array() {
            for f in list {
                let mut links = BTreeMap::new();
                if let Some(u) = f["ipfs"].as_str() {
                    links.insert("ipfs".to_string(), u.to_string());
                }
                if let Some(u) = f["nora"].as_str() {
                    links.insert("nora".to_string(), u.to_string());
                }
                files.push(FileInfo {
                    name: f["name"].as_str().unwrap_or("").to_string(),
                    role: f["role"].as_str().unwrap_or("").to_string(),
                    bytes: f["bytes"].as_u64().unwrap_or(0),
                    sha256: f["sha256"].as_str().unwrap_or("").to_string(),
                    cid: f["cid"].as_str().unwrap_or("").to_string(),
                    links,
                });
            }
        }
        let name = doc["name"].as_str().unwrap_or(&base).to_string();
        sites.push(SiteInfo {
            url: base,
            name,
            label: String::new(),
            version: doc["version"].as_str().unwrap_or("").to_string(),
            repo: doc["repo"].as_str().unwrap_or("").to_string(),
            published: doc["published"].as_str().unwrap_or("").to_string(),
            files,
        });
    }
    if sites.is_empty() {
        return Err("no sites could be read".to_string());
    }

    let mut name_counts: BTreeMap<String, usize> = BTreeMap::new();
    for s in &sites {
        *name_counts.entry(s.name.clone()).or_insert(0) += 1;
    }
    for s in sites.iter_mut() {
        s.label = s.name.clone();
        if name_counts.get(&s.name).copied().unwrap_or(0) > 1 {
            let (host, path) = split_url(&s.url);
            let p = path.trim_end_matches('/');
            s.label = format!("{} @ {}{}", s.name, host, if p.is_empty() { "/" } else { p });
        }
    }

    let mut artifacts: BTreeMap<String, Artifact> = BTreeMap::new();
    for s in &sites {
        for f in &s.files {
            let key = if !f.sha256.is_empty() {
                f.sha256.clone()
            } else {
                format!("{}:{}", s.name, f.name)
            };
            let a = artifacts.entry(key).or_insert_with(|| Artifact {
                name: f.name.clone(),
                bytes: f.bytes,
                sha256: f.sha256.clone(),
                cid: f.cid.clone(),
                sites: Vec::new(),
                links: BTreeMap::new(),
            });
            if !a.sites.contains(&s.label) {
                a.sites.push(s.label.clone());
            }
            for (k, v) in &f.links {
                a.links.entry(k.clone()).or_insert(v.clone());
            }
        }
    }
    let mut art_list: Vec<&Artifact> = artifacts.values().collect();
    art_list.sort_by(|a, b| b.sites.len().cmp(&a.sites.len()).then(a.name.cmp(&b.name)));

    let sites_json: Vec<Value> = sites
        .iter()
        .map(|s| {
            json!({
                "url": s.url,
                "name": s.name,
                "label": s.label,
                "version": s.version,
                "repo": s.repo,
                "published": s.published,
                "files": s.files.iter().map(|f| json!({
                    "name": f.name,
                    "role": f.role,
                    "bytes": f.bytes,
                    "sha256": f.sha256,
                    "cid": f.cid,
                    "links": f.links,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let arts_json: Vec<Value> = art_list
        .iter()
        .map(|a| {
            json!({
                "name": a.name,
                "bytes": a.bytes,
                "sha256": a.sha256,
                "cid": a.cid,
                "sites": a.sites,
                "links": a.links,
            })
        })
        .collect();
    let mesh = json!({
        "title": title,
        "generated": now_iso(),
        "sites": sites_json,
        "artifacts": arts_json,
        "counts": {
            "sites": sites.len(),
            "site_files": sites.iter().map(|s| s.files.len()).sum::<usize>(),
            "unique_artifacts": art_list.len(),
        },
    });

    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    write_file(&out.join("mesh.json"), format!("{}\n", serde_json::to_string_pretty(&mesh).unwrap()).as_bytes())?;
    write_file(&out.join("index.html"), render_html(&mesh).as_bytes())?;
    write_file(&out.join("_headers"), b"/*\n  Cache-Control: no-store\n")?;

    let summary = json!({
        "ok": true,
        "out": out.canonicalize().map(|p| p.display().to_string()).unwrap_or_else(|_| out.display().to_string()),
        "sites": sites.iter().map(|s| json!({"label": s.label, "url": s.url, "files": s.files.len()})).collect::<Vec<_>>(),
        "counts": mesh["counts"],
    });
    println!("{}", serde_json::to_string_pretty(&summary).unwrap());
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let rest = if args.is_empty() { &args[..] } else { &args[1..] };
    let result = match cmd {
        "deploy" => cmd_deploy(rest),
        "publish-crate" => cmd_publish_crate(rest),
        "mesh" => cmd_mesh(rest),
        "build-site" => build_site::cmd_build_site(rest),
        "publish-site" => publish_site::cmd_publish_site(rest),
        "publish-ipfs" => ipfs::cmd_publish_ipfs(rest),
        "publish-nora-raw" => raw::cmd_publish_nora_raw(rest),
        "" | "help" | "--help" | "-h" => {
            print!("{}", usage());
            Ok(())
        }
        other => Err(format!("unknown subcommand: {other}\n\n{}", usage())),
    };
    if let Err(e) = result {
        die(&e);
    }
}
