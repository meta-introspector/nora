//! publish-nora-raw — split one file into nora raw chunks plus a chunk list
//! JSON, with PUT/GET readback verify at each step.

use super::*;

const UA: &str = "publish-nora-raw-chunks/1.0";
const RAW_PREFIX: &str = "[publish-nora-raw]";

fn put_bytes(base: &str, key: &str, data: &[u8]) -> Result<(), String> {
    let url = format!("{}/raw/{key}", base.trim_end_matches('/'));
    let sha = sha256_hex(data);
    let mut code = curl_method("PUT", &url, Some(data), UA, 120).0;
    if code == 409 {
        match curl_get(&url) {
            Ok(old) if sha256_hex(&old) == sha => code = 200,
            _ => {
                let _ = curl_method("DELETE", &url, None, UA, 60);
                code = curl_method("PUT", &url, Some(data), UA, 120).0;
            }
        }
    }
    if !matches!(code, 200 | 201 | 204) {
        return Err(format!("PUT {key} failed with {code}"));
    }
    Ok(())
}

fn readback_ok(base: &str, key: &str, sha: &str) -> bool {
    match curl_get(&format!("{}/raw/{key}", base.trim_end_matches('/'))) {
        Ok(back) => sha256_hex(&back) == sha,
        Err(_) => false,
    }
}

pub fn cmd_publish_nora_raw(args: &[String]) -> Result<(), String> {
    let base = opt(args, "--base").unwrap_or_else(|| "http://127.0.0.1:4000".to_string());
    let public_base = opt(args, "--public-base").unwrap_or_else(|| "https://solana.solfunmeme.com/nora".to_string());
    let chunk_mi: f64 = opt(args, "--chunk-mi").and_then(|v| v.parse().ok()).unwrap_or(64.0);
    let dry = has(args, "--dry");
    let prefix_arg = opt(args, "--prefix").ok_or_else(|| "publish-nora-raw needs --prefix PREFIX".to_string())?;

    let mut file: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if matches!(a.as_str(), "--prefix" | "--chunk-mi" | "--base" | "--public-base") {
            i += 2;
            continue;
        }
        if a.starts_with("--") {
            i += 1;
            continue;
        }
        file = Some(a.clone());
        i += 1;
    }
    let file = file.ok_or_else(|| "publish-nora-raw needs FILE".to_string())?;
    let p = PathBuf::from(&file);
    let data = fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let sha = sha256_hex(&data);
    let chunk_size = (chunk_mi * 1024.0 * 1024.0) as usize;
    if chunk_size == 0 {
        return Err("--chunk-mi must be > 0".to_string());
    }
    let n = if data.is_empty() { 0 } else { (data.len() + chunk_size - 1) / chunk_size };
    let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let prefix = prefix_arg.trim_matches('/').to_string();
    println!("{RAW_PREFIX} {file}: {} bytes, {n} chunk(s) of {chunk_size} bytes", data.len());

    let base_trim = base.trim_end_matches('/');
    let pub_trim = public_base.trim_end_matches('/');
    let mut chunks: Vec<Value> = Vec::new();
    for i in 0..n {
        let start = i * chunk_size;
        let end = std::cmp::min(start + chunk_size, data.len());
        let part = &data[start..end];
        let csha = sha256_hex(part);
        let key = format!("{prefix}/chunks/{i:02}-{}.bin", &csha[..16]);
        println!("{RAW_PREFIX} chunk {i} {} bytes -> {key}", part.len());
        if !dry {
            put_bytes(&base, &key, part)?;
            if !readback_ok(&base, &key, &csha) {
                return Err(format!("readback mismatch for {key}"));
            }
        }
        chunks.push(json!({
            "index": i,
            "key": key,
            "url": format!("{base_trim}/raw/{key}"),
            "local_url": format!("{pub_trim}/raw/{key}"),
            "bytes": part.len(),
            "sha256": csha,
        }));
    }
    let doc = json!({
        "generated": now_iso(),
        "file": name,
        "bytes": data.len(),
        "sha256": sha,
        "chunk_size": chunk_size,
        "chunks": chunks,
        "reassemble": "join chunks in index order",
    });
    let entry_key = format!("{prefix}/{name}.chunks.json");
    let entry_sha = sha256_hex(serde_json::to_string(&doc).unwrap().as_bytes());
    let entry_sha = if dry { entry_sha } else {
        let entry_bytes = serde_json::to_string(&doc).unwrap();
        println!("{RAW_PREFIX} entry {entry_key}");
        put_bytes(&base, &entry_key, entry_bytes.as_bytes())?;
        let s = sha256_hex(entry_bytes.as_bytes());
        if !readback_ok(&base, &entry_key, &s) {
            return Err(format!("readback mismatch for {entry_key}"));
        }
        s
    };
    let entry = json!({
        "key": entry_key,
        "url": format!("{base_trim}/raw/{entry_key}"),
        "local_url": format!("{pub_trim}/raw/{entry_key}"),
        "sha256": entry_sha,
        "bytes": serde_json::to_string(&doc).unwrap().len(),
    });
    let out_path = PathBuf::from(format!("{}.nora-chunks.json", file));
    let local = json!({"chunk_list": doc, "entry": entry});
    let local_text = serde_json::to_string_pretty(&local).unwrap();
    if !dry {
        write_atomic(&out_path, format!("{local_text}\n").as_bytes())?;
    }
    println!("{}", serde_json::to_string_pretty(&json!({
        "file": file,
        "bytes": data.len(),
        "sha256": sha,
        "chunks": n,
        "dry": dry,
        "entry": entry,
        "local_chunk_list": out_path.display().to_string(),
    })).unwrap());
    Ok(())
}
