//! build-site — populate the NORA static site with our published data.
//!
//! Writes into the site dir (default ~/projects/nora-wasm-microsite or
//! $NORA_SITE_DIR): data/published.json, artifacts.json, manifest.json,
//! about.html, index.html (gui.html + artifacts table), cargo registry files
//! and health.

use super::*;

const IPFS_PUBLIC: &str = "https://ipfs-public.jmikedupont2.workers.dev/ipfs/";
const PUBLIC_RELAY: &str = "https://ipfs-public.jmikedupont2.workers.dev/relay";
const NORA_RAW: &str = "https://solana.solfunmeme.com/nora/raw/";
const PASTE_IPFS: &str = "https://solana.solfunmeme.com/pastebin/ipfs/";
const NORA_VERSION: &str = "0.1.0";
const SITE_URL: &str = "https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/";
const CHROOT: &str = "/mnt/data3/zos-iso/chroot-software";
const PACKAGES_SITE: &str = "/mnt/data3/zos-packages-site/zos-packages-2/data";
const IPFS_MANIFEST: &str = "/mnt/data3/kant/ipfs-public/cf/assets/manifest.json";

const CARGO_CRATES: &[(&str, &str, &str)] = &[
    ("nora-wasm", "0.1.0", "crate: sha256_hex, pin_parse (same source as nora.wasm)"),
    ("dasl-nora-smoke-test-20261021", "0.1.0", "crate: add(left, right)"),
    ("test-nora-prod", "0.1.0", "crate: hello()"),
];

fn load_json(p: &Path) -> Option<Value> {
    fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

fn sparse_rel(name: &str) -> String {
    let n = name.to_lowercase();
    if n.len() == 1 {
        return format!("1/{n}");
    }
    if n.len() == 2 {
        return format!("2/{n}");
    }
    if n.len() == 3 {
        return format!("3/{}/{}", &n[..1], n);
    }
    format!("{}/{}/{}", &n[..2], &n[2..4], n)
}

fn static_link(rel: &str) -> String {
    rel.strip_suffix(".html").unwrap_or(rel).to_string()
}

fn human_size(size: Option<i64>) -> String {
    match size {
        None => String::new(),
        Some(s) if s >= 1_048_576 => format!("{:.1} MB", s as f64 / 1_048_576.0),
        Some(s) => format!("{s} B"),
    }
}

fn sval<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

fn site_files(site: &Path) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    for (rel, role) in [("nora.wasm", "wasm"), ("gui.html", "gui"), ("demo.html", "demo")] {
        if site.join(rel).is_file() {
            out.push((rel.to_string(), role));
        }
    }
    out
}

pub fn cmd_build_site(args: &[String]) -> Result<(), String> {
    let home = env::var("HOME").unwrap_or_else(|_| "/home/mdupont".to_string());
    let site_dir = opt(args, "--site-dir")
        .or_else(|| env::var("NORA_SITE_DIR").ok())
        .unwrap_or_else(|| format!("{home}/projects/nora-wasm-microsite"));
    let site = PathBuf::from(&site_dir);
    let zos_artifacts = PathBuf::from(&home).join("projects/zos-cli/cloudflare/assets/artifacts.json");
    let extra_crates: BTreeMap<&str, PathBuf> =
        [("nora-wasm", PathBuf::from("/home/mdupont/projects/nora-wasm-crate/target/package/nora-wasm-0.1.0.crate"))]
            .into_iter()
            .collect();
    let crate_dirs = [
        PathBuf::from("/mnt/data3/ci-root/srv/data1/nora/storage/cargo"),
        PathBuf::from("/mnt/data1/nora/storage/cargo"),
    ];
    let generated = now_iso();

    let mut items: Vec<Value> = Vec::new();

    // 1. site assets
    let mut site_meta: Vec<Value> = Vec::new();
    for (rel, role) in site_files(&site) {
        let p = site.join(&rel);
        let data = fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let sha = sha256_hex(&data);
        let cid = raw_cid(&data);
        let nora_key = format!("nora-wasm/{NORA_VERSION}/{rel}");
        site_meta.push(json!({
            "name": rel, "role": role, "bytes": data.len(), "sha256": sha, "cid": cid,
            "ipfs": format!("{IPFS_PUBLIC}{cid}"),
            "nora": format!("{NORA_RAW}{nora_key}"),
            "nora_local": format!("http://127.0.0.1:4000/raw/{nora_key}"),
        }));
        items.push(json!({
            "group": "site", "name": rel, "version": NORA_VERSION,
            "description": format!("{role} — static file of this GUI page"),
            "bytes": data.len(), "sha256": sha, "cid": cid, "static": rel, "nora_key": nora_key,
        }));
    }

    // 1b. cargo sparse registry on this site
    let mut cargo_meta: Vec<Value> = Vec::new();
    for (name, ver, desc) in CARGO_CRATES {
        let mut src = extra_crates.get(name).cloned().filter(|p| p.is_file());
        if src.is_none() {
            for base in &crate_dirs {
                let cand = base.join(name).join(ver).join(format!("{name}-{ver}.crate"));
                if cand.is_file() {
                    src = Some(cand);
                    break;
                }
            }
        }
        let src = match src {
            Some(p) => p,
            None => {
                eprintln!("warn: crate {name} {ver} not found");
                continue;
            }
        };
        let data = fs::read(&src).map_err(|e| format!("{}: {e}", src.display()))?;
        let ck = sha256_hex(&data);
        let rel_dl = format!("cargo/api/v1/crates/{name}/{ver}/download");
        write_atomic(&site.join(&rel_dl), &data)?;
        let idx_rel = format!("cargo/index/{}", sparse_rel(name));
        let index_line = format!(
            "{}\n",
            serde_json::to_string(&json!({
                "cksum": ck, "deps": [], "features": {}, "links": null,
                "name": name, "vers": ver, "yanked": false,
            }))
            .unwrap()
        );
        write_atomic(&site.join(&idx_rel), index_line.as_bytes())?;
        let cid = raw_cid(&data);
        cargo_meta.push(json!({
            "name": name, "version": ver, "description": desc,
            "bytes": data.len(), "sha256": ck, "download": rel_dl, "index": idx_rel, "cid": cid,
        }));
        items.push(json!({
            "group": "cargo", "name": format!("{name}-{ver}.crate"), "version": ver,
            "description": desc, "bytes": data.len(), "sha256": ck, "cid": cid, "static": rel_dl,
        }));
    }
    write_atomic(
        &site.join("cargo/index/config.json"),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "dl": format!("{SITE_URL}cargo/api/v1/crates"),
                "api": format!("{SITE_URL}cargo"),
            }))
            .unwrap()
        )
        .as_bytes(),
    )?;
    let crate_names: Vec<String> = cargo_meta
        .iter()
        .map(|c| format!("{}@{}", sval(c, "name"), sval(c, "version")))
        .collect();
    write_atomic(
        &site.join("health"),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "ok": true, "name": "nora-wasm-demo",
                "cargo_index": format!("{SITE_URL}cargo/index/"),
                "crates": crate_names,
            }))
            .unwrap()
        )
        .as_bytes(),
    )?;

    // 2. zos-cli artifacts
    let zos = load_json(&zos_artifacts).unwrap_or_else(|| json!({}));
    let zos_version = sval(&zos, "version").to_string();
    let zos_commit: String = sval(&zos, "commit").chars().take(12).collect();
    if let Some(files) = zos.get("files").and_then(|v| v.as_array()) {
        for f in files {
            let nora_url = sval(f, "nora");
            let nora_key = if nora_url.contains("/nora/raw/") {
                nora_url.split_once("/nora/raw/").map(|(_, k)| k.to_string())
            } else {
                None
            };
            items.push(json!({
                "group": "zos-cli", "name": sval(f, "name"), "version": zos_version,
                "description": format!("{} — commit {zos_commit}", sval(f, "role")),
                "bytes": f.get("bytes").cloned().unwrap_or(Value::Null),
                "sha256": f.get("sha256").cloned().unwrap_or(Value::Null),
                "cid": f.get("cid").cloned().unwrap_or(Value::Null),
                "nora_key": nora_key,
            }));
        }
    }

    // 3. chroot-software
    let chroot = PathBuf::from(CHROOT);
    let ipfs_doc = load_json(&chroot.join("ipfs.json")).unwrap_or_else(|| json!({}));
    if let Some(entry) = load_json(&chroot.join("ipfs-entry.json")) {
        items.push(json!({
            "group": "chroot-software", "name": "chroot-software ipfs.json", "version": "0.20261227",
            "description": "IPFS map of the chroot closure files and chunks",
            "bytes": entry.get("bytes").cloned().unwrap_or(Value::Null),
            "sha256": entry.get("sha256").cloned().unwrap_or(Value::Null),
            "cid": entry.get("cid").cloned().unwrap_or(Value::Null),
            "nora_key": "chroot-software/0.20261227/ipfs.json",
        }));
    }
    let manifest = load_json(&chroot.join("MANIFEST.json")).unwrap_or_else(|| json!({}));
    let files_obj = manifest.get("files").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let tar_name = "packages/chroot-software-0.20261227.tar.zst";
    let nora_chunks = load_json(&chroot.join("packages/chroot-software-0.20261227.tar.zst.nora-chunks.json"))
        .unwrap_or_else(|| json!({}));
    let nora_entry = nora_chunks.get("entry").cloned().unwrap_or_else(|| json!({}));
    if let Some(tar) = files_obj.get(tar_name) {
        let chunks = ipfs_doc
            .get("files")
            .and_then(|v| v.get(tar_name))
            .and_then(|v| v.get("chunks"))
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        let nora_n = nora_chunks
            .get("chunk_list")
            .and_then(|v| v.get("chunks"))
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        let mut item = json!({
            "group": "chroot-software", "name": "chroot-software-0.20261227.tar.zst",
            "version": "0.20261227",
            "description": format!("chroot software closure archive ({chunks} IPFS chunks of 15 MiB; nora chunk list has {nora_n} chunks)"),
            "bytes": tar.get("bytes").cloned().unwrap_or(Value::Null),
            "sha256": tar.get("sha256").cloned().unwrap_or(Value::Null),
            "cid": null,
            "nora_key": "chroot-software/0.20261227/README.md",
        });
        if let Some(u) = nora_entry.get("url").and_then(|v| v.as_str()) {
            if !u.is_empty() {
                item["chunk_list"] = json!(u);
            }
        }
        items.push(item);
    }
    for (rel, meta) in &files_obj {
        if rel == tar_name {
            continue;
        }
        let base = Path::new(rel).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let key = format!("chroot-software/0.20261227/{base}");
        let ipfs_cid = ipfs_doc
            .get("files")
            .and_then(|v| v.get(rel))
            .and_then(|v| v.get("cid"))
            .cloned()
            .unwrap_or(Value::Null);
        items.push(json!({
            "group": "chroot-software", "name": rel, "version": "0.20261227",
            "description": "chroot software payload file",
            "bytes": meta.get("bytes").cloned().unwrap_or(Value::Null),
            "sha256": meta.get("sha256").cloned().unwrap_or(Value::Null),
            "cid": ipfs_cid, "nora_key": key,
        }));
    }

    // 4. packages ISOs
    let packages_site = PathBuf::from(PACKAGES_SITE);
    let versions = load_json(&packages_site.join("versions.json")).unwrap_or_else(|| json!({}));
    if let Some(versions) = versions.get("versions").and_then(|v| v.as_array()) {
        for v in versions {
            let layers: Vec<String> = v
                .get("layers")
                .and_then(|l| l.as_array())
                .map(|a| a.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect())
                .unwrap_or_default();
            let ipfs_entry = sval(v, "ipfs_entry");
            let urls: Vec<String> = if ipfs_entry.is_empty() { Vec::new() } else { vec![format!("{IPFS_PUBLIC}{ipfs_entry}")] };
            items.push(json!({
                "group": "iso", "name": sval(v, "iso"), "version": format!("packages-{}", sval(v, "version")),
                "description": format!("add-on ISO, layers: {}", layers.join(", ")),
                "bytes": v.get("bytes").cloned().unwrap_or(Value::Null),
                "sha256": v.get("sha256").cloned().unwrap_or(Value::Null),
                "cid": if ipfs_entry.is_empty() { Value::Null } else { json!(ipfs_entry) },
                "urls": urls,
                "chunk_list": if ipfs_entry.is_empty() { Value::Null } else { json!(format!("{IPFS_PUBLIC}{ipfs_entry}")) },
            }));
        }
    }

    // 5. packages payload and public IPFS count
    let pub_count = load_json(Path::new(IPFS_MANIFEST))
        .and_then(|v| v.as_object().map(|o| o.len()))
        .unwrap_or(0);
    let pkgs = load_json(&packages_site.join("index.json")).unwrap_or_else(|| json!({}));
    if pkgs.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
        let vendor_n = pkgs.get("vendor").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
        let registry_n = pkgs.get("registry").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
        items.push(json!({
            "group": "packages", "name": "zos-plugins index", "version": "0.2.0",
            "description": format!("{vendor_n} vendor crates + {registry_n} registry plugins"),
            "bytes": null, "sha256": null, "cid": null, "static": null, "nora_key": null,
        }));
    }

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for it in &items {
        *counts.entry(sval(it, "group").to_string()).or_insert(0) += 1;
    }
    let counts_json = serde_json::to_value(&counts).unwrap();
    let pub_doc = json!({
        "generated": generated,
        "site": "nora-wasm-demo",
        "nora_version": NORA_VERSION,
        "gateways": [IPFS_PUBLIC, PASTE_IPFS],
        "relays": [PUBLIC_RELAY],
        "nora_raw_base": NORA_RAW,
        "public_ipfs_count": pub_count,
        "counts": counts_json,
        "items": items,
    });
    let data_dir = site.join("data");
    write_atomic(&data_dir.join("published.json"), format!("{}\n", serde_json::to_string_pretty(&pub_doc).unwrap()).as_bytes())?;

    // about.html
    let mut rows: Vec<String> = Vec::new();
    for it in &items {
        let mut links: Vec<String> = Vec::new();
        if let Some(st) = it.get("static").and_then(|v| v.as_str()) {
            links.push(format!("<a href=\"{}\">static</a>", esc(&static_link(st))));
        }
        if let Some(cid) = it.get("cid").and_then(|v| v.as_str()) {
            links.push(format!("<a href=\"{}\">ipfs-public</a>", esc(&format!("{IPFS_PUBLIC}{cid}"))));
            links.push(format!("<a href=\"{}\">pastebin ipfs</a>", esc(&format!("{PASTE_IPFS}{cid}"))));
        }
        if let Some(k) = it.get("nora_key").and_then(|v| v.as_str()) {
            links.push(format!("<a href=\"{}\">nora</a>", esc(&format!("{NORA_RAW}{k}"))));
        }
        if let Some(cl) = it.get("chunk_list").and_then(|v| v.as_str()) {
            links.push(format!("<a href=\"{}\">chunk list</a>", esc(cl)));
        }
        let name = sval(it, "name");
        let mut cell = format!("<td><strong>{}</strong>", esc(name));
        if !sval(it, "version").is_empty() {
            cell.push_str(&format!(" <span class=\"muted\">{}</span>", esc(sval(it, "version"))));
        }
        if !sval(it, "description").is_empty() {
            cell.push_str(&format!("<br><span class=\"muted\">{}</span>", esc(sval(it, "description"))));
        }
        cell.push_str("</td>");
        let sha = sval(it, "sha256");
        let sha_cell = if sha.is_empty() { String::new() } else { format!("{}…", esc(&sha.chars().take(16).collect::<String>())) };
        let links_cell = if links.is_empty() { "—".to_string() } else { links.join(" · ") };
        rows.push(format!(
            "<tr>{cell}<td><span class=\"chip\">{}</span></td><td class=\"num\">{}</td><td class=\"mono\">{sha_cell}</td><td>{links_cell}</td></tr>",
            esc(sval(it, "group")),
            esc(&human_size(it.get("bytes").and_then(|v| v.as_i64()))),
        ));
    }
    let mut art_rows: Vec<String> = Vec::new();
    for s in &site_meta {
        let cid = sval(s, "cid");
        art_rows.push(format!(
            "<tr><td><code>{}</code></td><td>{}</td><td class=\"num\">{}</td><td class=\"mono\">{}…</td><td class=\"mono\">{}</td><td><a href=\"{}\">ipfs-public</a> · <a href=\"{}\">nora</a></td></tr>",
            esc(sval(s, "name")), esc(sval(s, "role")), s.get("bytes").and_then(|v| v.as_u64()).unwrap_or(0),
            esc(&sval(s, "sha256").chars().take(16).collect::<String>()), esc(cid),
            esc(&format!("{IPFS_PUBLIC}{cid}")), esc(sval(s, "nora")),
        ));
    }
    let art_table = art_rows.join("\n");
    let mut cargo_rows: Vec<String> = Vec::new();
    for c in &cargo_meta {
        cargo_rows.push(format!(
            "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td class=\"num\">{}</td><td class=\"mono\">{}…</td><td class=\"mono\">{}</td><td><a href=\"{}\">index</a> · <a href=\"{}\">download</a> · <a href=\"{}\">ipfs-public</a></td></tr>",
            esc(sval(c, "name")), esc(sval(c, "version")), esc(sval(c, "description")),
            c.get("bytes").and_then(|v| v.as_u64()).unwrap_or(0),
            esc(&sval(c, "sha256").chars().take(16).collect::<String>()), esc(sval(c, "cid")),
            esc(sval(c, "index")), esc(sval(c, "download")),
            esc(&format!("{IPFS_PUBLIC}{}", sval(c, "cid"))),
        ));
    }
    let counts_str: Vec<String> = counts.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    let about_html = format!(r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>NORA WAM — artifacts, GUI, published data</title>
    <style>
        :root {{ color-scheme: dark; }}
        body {{ font-family: system-ui, sans-serif; max-width: 960px; margin: 2rem auto; padding: 0 1rem; line-height: 1.55; background:#0c1014; color:#dbe2ea; }}
        h1 {{ border-bottom: 2px solid #00d4aa; padding-bottom: 0.5rem; }}
        h2 {{ font-size: 1.1rem; margin-top: 2rem; color:#9fb0c2; text-transform:uppercase; letter-spacing:.04em; }}
        a {{ color: #7fb6ff; }} .muted {{ color:#8b98a8; }}
        .card {{ border: 1px solid #22303f; border-radius: 6px; padding: 1rem; margin: 1rem 0; background: #101820; }}
        code {{ font-family: ui-monospace, monospace; background: #14202c; padding: 0.1rem 0.35rem; border-radius: 3px; font-size: 0.86em; }}
        .status {{ padding: 0.15rem 0.5rem; background: #12331f; color: #8df08d; border-radius: 4px; font-size: 0.8em; }}
        table {{ width: 100%; border-collapse: collapse; margin-top: .5rem; font-size: 0.9em; }}
        th, td {{ text-align: left; padding: .35rem .4rem; border-bottom: 1px solid #1b2735; vertical-align: top; }}
        th {{ color: #9fb0c2; font-weight: 500; }}
        td.num {{ text-align: right; font-variant-numeric: tabular-nums; }}
        .chip {{ display:inline-block; padding:.05rem .45rem; border-radius:999px; font-size:.72rem; border:1px solid #2f4a63; color:#9fc6ff; }}
        .btn {{ display:inline-block; padding:.55rem 1.1rem; border-radius:6px; background:#1e6b45; color:#eaffef; border:1px solid #2f9a66; text-decoration:none; font-weight:600; }}
        .btn.alt {{ background:#14304d; border-color:#2f5f8a; color:#cfe6ff; }}
    </style>
</head>
<body>
    <h1>NORA WAM</h1>
    <p>Pure NORA hash and verification functions compiled to <code>wasm32-unknown-unknown</code>, and the static page for
    our published data on IPFS and nora raw.</p>

    <div class="card">
        <strong>Status:</strong> <span class="status">ready</span><br>
        <strong>Module:</strong> <code>nora.wasm</code> (~52 KB, zero dependencies)<br>
        <strong>Published nodes:</strong> {} ({})<br>
        <strong>Public IPFS list:</strong> <a href="{}/api/list">{} CIDs</a>
    </div>

    <div class="card" id="gui">
        <h2 style="margin-top:0">NORA GUI</h2>
        <p>The site lists every published artifact with its static copy, IPFS gateways and nora raw links.
        The page is plain HTML. The wasm module <code>nora.wasm</code> exports the page HTML directly
        (<code>html_ptr</code>/<code>html_len</code>) for a wasm loader.</p>
        <p><a class="btn" href="./">Open the NORA page →</a>
        <a class="btn alt" href="demo">NORA WAM demo →</a> <a href="gui">standalone gui page</a></p>
    </div>

    <h2>Artifacts</h2>
    <p class="muted">The NORA WAM files of this site (<a href="artifacts.json">artifacts.json</a>).
    Dataset last written {}</p>
    <table>
      <thead><tr><th>file</th><th>role</th><th class="num">bytes</th><th>sha256</th><th>CID</th><th>mirrors</th></tr></thead>
      <tbody>
      {art_table}
      </tbody>
    </table>

    <h2>Published data nodes</h2>
    <p class="muted">Generated {} into <a href="data/published.json">data/published.json</a>.
    Every CID is a raw CIDv1 block, served by the public IPFS Worker at <code>/ipfs/&lt;cid&gt;</code> and
    the pastebin IPFS gateway; files are also on nora raw. Large archives use a chunk list.</p>
    <table>
      <thead><tr><th>name</th><th>group</th><th class="num">bytes</th><th>sha256</th><th>mirrors</th></tr></thead>
      <tbody>
      {}
      </tbody>
    </table>

    <h2>Cargo registry on this site</h2>
    <p class="muted">This static site is also a Cargo sparse registry. Index:
    <code>sparse+{}cargo/index/</code>; config: <a href="cargo/index/config.json">cargo/index/config.json</a>;
    health: <a href="health">health</a>.</p>
    <pre><code>[registries.nora-site]
index = "sparse+{}cargo/index/"</code></pre>
    <p>In a project: <code>dep = {{ version = "0.1.0", registry = "nora-site" }}</code>. Then <code>cargo build</code>.
    The nora CLI can read the same site: <code>nora mirror cargo --lockfile Cargo.lock --registry {} --json</code>.</p>
    <table>
      <thead><tr><th>crate</th><th>version</th><th>what</th><th class="num">bytes</th><th>sha256</th><th>CID</th><th>links</th></tr></thead>
      <tbody>
      {}
      </tbody>
    </table>

    <h2>Operations</h2>
    <ul>
        <li><code>sha256Hex(data)</code> — SHA-256 hex digest</li>
        <li><code>sha256Bytes(data)</code> — 32-byte raw digest</li>
        <li><code>verify(data, expectedHex)</code> — integrity verification</li>
        <li><code>pinParse(text)</code> — NDJSON pin-log parsing</li>
    </ul>

    <h2>Files</h2>
    <p><a href="artifacts.json">artifacts.json</a> · <a href="manifest.json">manifest.json</a> ·
    <a href="data/published.json">data/published.json</a> · <a href="./">gui (index)</a> ·
    <a href="nora.wasm">nora.wasm</a></p>
</body>
</html>
"#,
        items.len(),
        counts_str.join(", "),
        IPFS_PUBLIC.trim_end_matches("/ipfs/"),
        pub_count,
        generated,
        generated,
        rows.join("\n"),
        SITE_URL,
        SITE_URL,
        SITE_URL.trim_end_matches('/'),
        cargo_rows.join("\n"),
    );
    write_atomic(&site.join("about.html"), about_html.as_bytes())?;

    // index.html IS the gui: gui.html plus a server-rendered artifacts table
    let gui_src = fs::read_to_string(site.join("gui.html")).map_err(|e| format!("gui.html: {e}"))?;
    let marker = "<h1>NORA static GUI</h1>";
    if !gui_src.contains(marker) {
        return Err("gui.html: marker not found".to_string());
    }
    let art_section = format!(
        r#"<section class="card" id="artifacts" style="margin-top:.8rem">
  <h2 style="margin-top:0">Artifacts — files of this site</h2>
  <table>
    <thead><tr><th>file</th><th>role</th><th class="num">bytes</th><th>sha256</th><th>CID</th><th>mirrors</th></tr></thead>
    <tbody>
    {art_table}
    </tbody>
  </table>
  <p class="muted" style="margin:.5rem 0 0">All published data: <a href="data/published.json">data/published.json</a> ·
  <a href="artifacts.json">artifacts.json</a> · <a href="about">about, operations and full published data index</a></p>
</section>"#
    );
    let index_html = gui_src.replacen(marker, &format!("{marker}\n{art_section}"), 1);
    write_atomic(&site.join("index.html"), index_html.as_bytes())?;

    // artifacts.json
    let index_bytes = index_html.as_bytes();
    let index_cid = raw_cid(index_bytes);
    let index_sha = sha256_hex(index_bytes);
    let mut art_files = site_meta.clone();
    art_files.push(json!({
        "name": "index.html", "role": "index", "bytes": index_bytes.len(),
        "sha256": index_sha, "cid": index_cid, "ipfs": format!("{IPFS_PUBLIC}{index_cid}"),
        "nora": format!("{NORA_RAW}nora-wasm/{NORA_VERSION}/index.html"),
        "nora_local": format!("http://127.0.0.1:4000/raw/nora-wasm/{NORA_VERSION}/index.html"),
    }));
    let artifacts_doc = json!({
        "name": "nora-wasm-demo",
        "version": NORA_VERSION,
        "repo": "https://github.com/meta-introspector/zos-cli",
        "built_with": "nix build .#nora-wasm-demo",
        "published": generated,
        "site": SITE_URL,
        "files": art_files,
        "published_data": {
            "file": "data/published.json",
            "count": items.len(),
            "counts": counts_json,
            "public_ipfs_count": pub_count,
        },
    });
    write_atomic(&site.join("artifacts.json"), format!("{}\n", serde_json::to_string_pretty(&artifacts_doc).unwrap()).as_bytes())?;

    // manifest.json
    let pub_bytes = fs::metadata(data_dir.join("published.json")).map(|m| m.len()).unwrap_or(0);
    let art_bytes = fs::metadata(site.join("artifacts.json")).map(|m| m.len()).unwrap_or(0);
    let mut manifest_artifacts: Vec<Value> = site_meta
        .iter()
        .map(|s| json!({"name": sval(s, "name"), "bytes": s.get("bytes"), "path": sval(s, "name"), "cid": sval(s, "cid")}))
        .collect();
    manifest_artifacts.push(json!({"name": "index.html", "bytes": index_bytes.len(), "path": "index.html", "cid": index_cid}));
    manifest_artifacts.push(json!({"name": "data/published.json", "bytes": pub_bytes, "path": "data/published.json"}));
    manifest_artifacts.push(json!({"name": "artifacts.json", "bytes": art_bytes, "path": "artifacts.json"}));
    let manifest_doc = json!({
        "slug": "nora-wasm-demo",
        "title": "nora-wasm-demo",
        "generated": generated,
        "sourcePaste": "",
        "contentCid": "",
        "room": "",
        "roomPost": "",
        "relay": PUBLIC_RELAY,
        "relays": [PUBLIC_RELAY],
        "gateways": [IPFS_PUBLIC, PASTE_IPFS],
        "nora_raw_base": NORA_RAW,
        "published": "data/published.json",
        "gui": "gui.html",
        "about": "about.html",
        "summary": "NORA registry pure functions compiled to wasm32-unknown-unknown and the published data index.",
        "artifacts": manifest_artifacts,
    });
    write_atomic(&site.join("manifest.json"), format!("{}\n", serde_json::to_string_pretty(&manifest_doc).unwrap()).as_bytes())?;

    println!(
        "{}",
        json!({"site": site_dir, "items": items.len(), "counts": counts_json, "public_ipfs_count": pub_count, "index_cid": index_cid})
    );
    Ok(())
}
