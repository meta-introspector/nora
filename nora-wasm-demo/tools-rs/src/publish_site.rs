//! publish-site — rsync the site to the microsite root, queue the publish job,
//! wait for it, then fetch every file from the microsite URL and check sha256.

use super::*;

const CF_BASE: &str = "https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/";
const QUEUE: &str = "/mnt/data3/kant/microsite-publish-queue";
const MICRO_ROOT: &str = "/var/lib/kant-microsite";

fn run_cmd(cmd: &str, args: &[String]) -> Result<(), String> {
    println!("+ {cmd} {}", args.join(" "));
    let status = Command::new(cmd)
        .args(args)
        .status()
        .map_err(|e| format!("{cmd}: {e}"))?;
    if !status.success() {
        return Err(format!("command failed ({:?}): {cmd} {}", status.code(), args.join(" ")));
    }
    Ok(())
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let p = entry.path();
        if p.is_dir() {
            walk(root, &p, out)?;
        } else if p.is_file() {
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            if p.file_name().map(|n| n == "flake.nix" || n == "flake.lock").unwrap_or(false)
                || p.extension().map(|e| e == "log").unwrap_or(false)
            {
                continue;
            }
            out.push((rel, p));
        }
    }
    Ok(())
}

pub fn cmd_publish_site(args: &[String]) -> Result<(), String> {
    let home = env::var("HOME").unwrap_or_else(|_| "/home/mdupont".to_string());
    let site_dir = opt(args, "--site-dir").unwrap_or_else(|| format!("{home}/projects/nora-wasm-microsite"));
    let slug = opt(args, "--slug").unwrap_or_else(|| "nora-wasm-demo".to_string());
    let timeout: u64 = opt(args, "--timeout").and_then(|v| v.parse().ok()).unwrap_or(300);
    let src = PathBuf::from(&site_dir);
    if !src.join("index.html").is_file() {
        return Err(format!("site not built: {}", src.display()));
    }
    let dest = format!("{MICRO_ROOT}/{slug}");
    run_cmd("sudo", &["-n".into(), "mkdir".into(), "-p".into(), MICRO_ROOT.into()])?;
    let src_slash = format!("{}/", src.display());
    let dest_slash = format!("{dest}/");
    run_cmd(
        "sudo",
        &[
            "-n".into(),
            "rsync".into(),
            "-a".into(),
            "--delete".into(),
            "--exclude".into(),
            "result".into(),
            "--exclude".into(),
            "*.log".into(),
            "--exclude".into(),
            "flake.nix".into(),
            "--exclude".into(),
            "flake.lock".into(),
            src_slash,
            dest_slash,
        ],
    )?;
    run_cmd("sudo", &["-n".into(), "chown".into(), "-R".into(), "kant:kant".into(), dest.clone()])?;
    run_cmd("sudo", &["-n".into(), "chmod".into(), "-R".into(), "a+rX".into(), dest.clone()])?;
    fs::create_dir_all(QUEUE).map_err(|e| format!("{QUEUE}: {e}"))?;
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let job = format!("{ms}-{slug}");
    let jobp = format!("{QUEUE}/{job}.json");
    let tmp = format!("{jobp}.tmp");
    fs::write(&tmp, serde_json::to_string(&json!({"slug": slug})).unwrap()).map_err(|e| format!("{tmp}: {e}"))?;
    fs::rename(&tmp, &jobp).map_err(|e| format!("{jobp}: {e}"))?;
    println!("queued job {job}");

    let done = format!("{QUEUE}/done/{job}.json");
    let deadline = Instant::now() + Duration::from_secs(timeout);
    let mut result: Option<Value> = None;
    while Instant::now() < deadline {
        if Path::new(&done).is_file() {
            if let Ok(b) = fs::read(&done) {
                if let Ok(v) = serde_json::from_slice::<Value>(&b) {
                    result = Some(v);
                    break;
                }
            }
        }
        thread::sleep(Duration::from_secs(2));
    }
    let result = result.ok_or_else(|| format!("job did not finish in {timeout}s"))?;
    println!(
        "job result: {}",
        json!({
            "ok": result.get("ok"),
            "cf_url": result.get("cf_url"),
            "version_id": result.get("version_id"),
            "error": result.get("error"),
        })
    );
    if !result.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        let output = result.get("output").and_then(|v| v.as_str()).unwrap_or("");
        let tail: String = {
            let chars: Vec<char> = output.chars().collect();
            let start = chars.len().saturating_sub(3000);
            chars[start..].iter().collect()
        };
        eprintln!("{tail}");
        return Err("microsite publish failed".to_string());
    }

    let base = format!("{CF_BASE}{slug}/");
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    walk(&src, &src, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut checks: Vec<Value> = Vec::new();
    for (rel, p) in &files {
        let url = if rel == "index.html" { base.clone() } else { format!("{base}{rel}") };
        let want = fs::read(p).map(|b| sha256_hex(&b)).unwrap_or_default();
        let mut done_one = false;
        for attempt in 0..3 {
            let (code, body) = curl_status(&url);
            if code == 200 {
                let ok = sha256_hex(&body) == want;
                checks.push(json!({"path": rel, "url": url, "code": code, "bytes": body.len(), "ok": ok}));
                done_one = true;
                break;
            }
            if attempt == 2 {
                checks.push(json!({"path": rel, "url": url, "code": code, "ok": false}));
                done_one = true;
            } else {
                thread::sleep(Duration::from_secs(2));
            }
        }
        let _ = done_one;
    }
    let bad: Vec<Value> = checks.iter().filter(|c| !c.get("ok").and_then(|v| v.as_bool()).unwrap_or(false)).cloned().collect();
    let receipt = json!({
        "publishedAt": now_iso(),
        "slug": slug,
        "site_url": base,
        "job": job,
        "version_id": result.get("version_id"),
        "files": files.len(),
        "checks": checks,
        "all_ok": bad.is_empty(),
    });
    let rp = src.join(format!("{slug}.receipt.json"));
    write_atomic(&rp, format!("{}\n", serde_json::to_string_pretty(&receipt).unwrap()).as_bytes())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "all_ok": receipt["all_ok"],
            "site_url": base,
            "files": files.len(),
            "failed": bad,
            "receipt": rp.display().to_string(),
            "version_id": receipt["version_id"],
        }))
        .unwrap()
    );
    if !bad.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

use std::time::Instant;
