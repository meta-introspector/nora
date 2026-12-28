// nora-room.js — pure room, invite and crypto helpers for the NORA static GUI.
// Copied from the ipfs-public loader (loader.js, lines 1-476): no DOM code.

// loader.js — minimal browser loader for encrypted IPFS content shared in a
// Kant room (private chat channel).  The room invite in the URL fragment is
// the only key: it never leaves the browser.
//
// Pure functions are exported for tests; the UI runs only in a document.

const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder();
const CF_BASE = "https://ipfs-public.jmikedupont2.workers.dev";

// ── bytes / hex / ascii ────────────────────────────────────────────────

export function bytesToHex(b) {
  let s = "";
  for (const x of b) s += x.toString(16).padStart(2, "0");
  return s;
}

export function hexToBytes(s) {
  const out = new Uint8Array(s.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(s.slice(i * 2, i * 2 + 2), 16);
  return out;
}

function asciiBytes(s) {
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i) & 0xff;
  return out;
}

function asciiChars(b) {
  let s = "";
  for (const x of b) s += String.fromCharCode(x);
  return s;
}

function concat(parts) {
  let n = 0;
  for (const p of parts) n += p.length;
  const out = new Uint8Array(n);
  let o = 0;
  for (const p of parts) { out.set(p, o); o += p.length; }
  return out;
}

// ── Kant witness: 4 salted FNV-1a rounds, big-endian u64 each ───────────

const FNV_OFFSET = 0xcbf29ce484222325n;
const FNV_PRIME = 0x100000001b3n;
const U64 = 0xffffffffffffffffn;

function fnv1a(bytes) {
  let h = FNV_OFFSET;
  for (const b of bytes) {
    h ^= BigInt(b);
    h = (h * FNV_PRIME) & U64;
  }
  return h;
}

export function witness(bytes) {
  const out = new Uint8Array(32);
  for (let i = 0; i < 4; i++) {
    const inp = new Uint8Array(bytes.length + 1);
    inp[0] = i;
    inp.set(bytes, 1);
    const v = fnv1a(inp);
    for (let j = 0; j < 8; j++) out[i * 8 + j] = Number((v >> BigInt(56 - j * 8)) & 0xffn);
  }
  return bytesToHex(out);
}

// minimal big-endian natural number, as the Rust plugin writes it
function natToBytes(n) {
  const out = [];
  while (n > 0) { out.push(Number(n & 0xffn)); n >>= 8n; }
  out.reverse();
  return new Uint8Array(out);
}

function bytesToNat(b) {
  let n = 0n;
  for (const x of b) n = (n << 8n) | BigInt(x);
  return n;
}

// ── invite parsing ──────────────────────────────────────────────────────

export function parseInvite(text) {
  let s = String(text || "").trim();
  const hashAt = s.lastIndexOf("#");
  if (hashAt >= 0) s = s.slice(hashAt + 1);
  const m = s.match(/[0-9a-f:]{20,}/);
  if (!m) return null;
  const parts = m[0].split(":").map((p) => {
    if (p.length % 2 !== 0 || !/^[0-9a-f]*$/.test(p)) return null;
    return hexToBytes(p);
  });
  if (parts.some((p) => p === null) || parts.length < 4) return null;
  if (asciiChars(parts[0]) !== "kzinvite") return null;
  const relay = asciiChars(parts[1]).replace(/\/+$/, "");
  if (!relay) return null;
  try {
    const u = new URL(relay);
    if (u.protocol !== "https:" && u.protocol !== "http:") return null;
  } catch { return null; }
  const secret = parts[2];
  if (secret.length !== 32) return null;
  const peer = asciiChars(parts[3]);
  if (!peer) return null;
  // A pool of relays may follow the peer: each extra colon field is a
  // hex-encoded relay URL.  Users can also put a comma-separated list in a
  // `relays=` query parameter of the page URL.
  const relays = [relay];
  for (let i = 4; i < parts.length; i++) {
    const r = asciiChars(parts[i]).replace(/\/+$/, "");
    if (r && r !== relay && !relays.includes(r)) {
      try { const u = new URL(r); if (u.protocol === "https:" || u.protocol === "http:") relays.push(r); } catch {}
    }
  }
  try {
    const u = new URL(text);
    const q = u.searchParams.get("relays");
    if (q) for (const r of q.split(",")) {
      const rr = r.trim().replace(/\/+$/, "");
      if (rr && !relays.includes(rr)) {
        try { const uu = new URL(rr); if (uu.protocol === "https:" || uu.protocol === "http:") relays.push(rr); } catch {}
      }
    }
  } catch {}
  return { relay, relays, secret, peer, code: m[0] };
}

export function deriveRoom(secret) {
  return witness(secret);
}

// ── room chat lines ─────────────────────────────────────────────────────

function msgCore(room, sender, seq, body) {
  return concat([
    asciiBytes(room), new Uint8Array([0]),
    asciiBytes(sender), new Uint8Array([0]),
    natToBytes(seq), new Uint8Array([0]),
    body,
  ]);
}

export function parseRoomLine(line, room) {
  const env = String(line).split(":").map((p) => {
    if (p.length % 2 !== 0 || !/^[0-9a-f]*$/.test(p)) return null;
    return hexToBytes(p);
  });
  if (env.some((p) => p === null) || env.length < 6) return null;
  const tag = asciiChars(env[0]);
  if (tag !== "kzchat" && tag !== "kzat") return null;
  const msgRoom = asciiChars(env[1]);
  if (room && msgRoom !== room) return null;
  const sender = asciiChars(env[2]);
  const seq = bytesToNat(env[3]);
  const body = env[4];
  let ok = false;
  let at = null;
  if (tag === "kzchat" && env.length === 6) {
    const w = asciiChars(env[5]);
    ok = witness(msgCore(msgRoom, sender, seq, body)) === w;
  } else if (tag === "kzat" && env.length === 7) {
    at = Number(bytesToNat(env[5]));
    const w = asciiChars(env[6]);
    const core = concat([asciiBytes("kzat"), new Uint8Array([0]),
      msgCore(msgRoom, sender, seq, body), new Uint8Array([0]), natToBytes(BigInt(at))]);
    ok = witness(core) === w;
  }
  if (!ok) return null;
  return { room: msgRoom, sender, seq: seq.toString(), text: textDecoder.decode(body), at };
}

export function parseRoomLines(lines, room) {
  const seen = new Set();
  const out = [];
  for (const line of lines || []) {
    const m = parseRoomLine(line, room);
    if (!m || seen.has(line)) continue;
    seen.add(line);
    out.push(m);
  }
  out.sort((a, b) => (BigInt(a.seq) < BigInt(b.seq) ? -1 : BigInt(a.seq) > BigInt(b.seq) ? 1 : 0));
  return out;
}

export function encodeChatLine(room, sender, seq, text) {
  const seqBig = typeof seq === "bigint" ? seq : BigInt(seq);
  const body = textEncoder.encode(String(text));
  const w = witness(msgCore(String(room), String(sender), seqBig, body));
  return [
    bytesToHex(asciiBytes("kzchat")),
    bytesToHex(asciiBytes(String(room))),
    bytesToHex(asciiBytes(String(sender))),
    bytesToHex(natToBytes(seqBig)),
    bytesToHex(body),
    bytesToHex(asciiBytes(w)),
  ].join(":");
}

// Post one chat line.  The owner invite in x-kant-invite avoids the relay's
// anonymous rate limit; a valid line still carries its own witness.
export async function postChat(invite, room, sender, seq, text, fetchFn = fetch) {
  const line = encodeChatLine(room, sender, seq, text);
  const headers = { "content-type": "text/plain" };
  if (invite && invite.code) headers["x-kant-invite"] = invite.code;
  const res = await fetchFn(`${invite.relay}/room/${encodeURIComponent(room)}`, {
    method: "POST", headers, body: line,
  });
  let out = null;
  try { out = await res.json(); } catch {}
  if (!res.ok || !out || out.ok !== true) {
    throw new Error((out && out.error) || `HTTP ${res.status}`);
  }
  return { line, ...out };
}

// ── spam reports and activity ────────────────────────────────────────────
// A spam report is an ordinary witnessed chat line with a fixed prefix, so it
// needs no new relay endpoint and the room bridges carry it like any message:
//   [report-spam] target=<uri-encoded sender> seq=<seq> digest=<sha256 of body>

export const REPORT_PREFIX = "[report-spam] ";

export const reportKey = (sender, seq) => `${sender}\u0000${seq}`;

export function reportTargets(messages) {
  const out = new Set();
  for (const m of messages || []) {
    const t = String(m.text ?? "").trim();
    if (!t.startsWith(REPORT_PREFIX)) continue;
    const mm = t.match(/^\[report-spam\] target=(\S+) seq=(\d+)(?: digest=([0-9a-f]{64}))?/);
    if (!mm) continue;
    let target = mm[1];
    try { target = decodeURIComponent(target); } catch {}
    out.add(reportKey(target, mm[2]));
  }
  return out;
}

export function formatReport(sender, seq, digest) {
  return `${REPORT_PREFIX}target=${encodeURIComponent(String(sender))} seq=${seq} digest=${digest}`;
}

export function roomActivity(messages) {
  const bySender = new Map();
  let chat = 0, shares = 0, reports = 0;
  for (const m of messages || []) {
    const t = String(m.text ?? "").trimStart();
    if (t.startsWith("KZPUB1 ")) shares += 1;
    else if (t.startsWith(REPORT_PREFIX)) reports += 1;
    else chat += 1;
    const s = String(m.sender ?? "unknown");
    bySender.set(s, (bySender.get(s) || 0) + 1);
  }
  const senders = [...bySender.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  return { total: (messages || []).length, chat, shares, reports, senders };
}

export function kzpubRecords(messages) {
  const out = [];
  for (const m of messages) {
    const t = m.text.trimStart();
    if (!t.startsWith("KZPUB1 ")) continue;
    let rec;
    try { rec = JSON.parse(t.slice(7).trim()); } catch { continue; }
    if (!rec || typeof rec.cid !== "string" || !rec.cid || typeof rec.key !== "string") continue;
    if (!/^[0-9a-f]{64}$/.test(rec.key)) continue;
    out.push({ ...rec, sender: m.sender, seq: m.seq });
  }
  return out;
}

// ── virtual site helpers ────────────────────────────────

export function fileName(rec) {
  const n = String(rec.name || rec.cid || "file").replace(/\\/g, "/").split("/").pop();
  return n || String(rec.cid || "file");
}

// Latest record for each file name (higher seq wins).
export function latestByName(records) {
  const best = new Map();
  for (const rec of records || []) {
    const name = fileName(rec);
    const cur = best.get(name);
    if (!cur || BigInt(rec.seq || "0") >= BigInt(cur.seq || "0")) best.set(name, rec);
  }
  return best;
}

const EXT_MIME = {
  html: "text/html; charset=utf-8",
  htm: "text/html; charset=utf-8",
  js: "text/javascript; charset=utf-8",
  mjs: "text/javascript; charset=utf-8",
  css: "text/css; charset=utf-8",
  wasm: "application/wasm",
  json: "application/json",
  svg: "image/svg+xml",
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  ico: "image/x-icon",
  md: "text/markdown; charset=utf-8",
  txt: "text/plain; charset=utf-8",
  xml: "application/xml",
  pdf: "application/pdf",
  woff2: "font/woff2",
};

export function mimeFor(name, mime) {
  if (typeof mime === "string" && mime.trim()) return mime.trim();
  const ext = String(name || "").toLowerCase().split(".").pop();
  return EXT_MIME[ext] || "application/octet-stream";
}

// ── XChaCha20-Poly1305 (pure JS, no dependencies) ───────────────────────

const CHACHA_CONST = [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574];

function u32le(b, o) {
  return (b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24)) >>> 0;
}

function rotl(v, c) {
  return ((v << c) | (v >>> (32 - c))) >>> 0;
}

function qr(x, a, b, c, d) {
  x[a] = (x[a] + x[b]) >>> 0; x[d] = rotl(x[d] ^ x[a], 16);
  x[c] = (x[c] + x[d]) >>> 0; x[b] = rotl(x[b] ^ x[c], 12);
  x[a] = (x[a] + x[b]) >>> 0; x[d] = rotl(x[d] ^ x[a], 8);
  x[c] = (x[c] + x[d]) >>> 0; x[b] = rotl(x[b] ^ x[c], 7);
}

function doubleRounds(x) {
  for (let i = 0; i < 10; i++) {
    qr(x, 0, 4, 8, 12); qr(x, 1, 5, 9, 13); qr(x, 2, 6, 10, 14); qr(x, 3, 7, 11, 15);
    qr(x, 0, 5, 10, 15); qr(x, 1, 6, 11, 12); qr(x, 2, 7, 8, 13); qr(x, 3, 4, 9, 14);
  }
}

function chachaBlock(key, counter, nonce12) {
  const init = new Uint32Array(16);
  for (let i = 0; i < 4; i++) init[i] = CHACHA_CONST[i];
  for (let i = 0; i < 8; i++) init[4 + i] = u32le(key, i * 4);
  init[12] = counter >>> 0;
  for (let i = 0; i < 3; i++) init[13 + i] = u32le(nonce12, i * 4);
  const x = new Uint32Array(init);
  doubleRounds(x);
  const out = new Uint8Array(64);
  for (let i = 0; i < 16; i++) {
    const v = (x[i] + init[i]) >>> 0;
    out[i * 4] = v & 0xff;
    out[i * 4 + 1] = (v >>> 8) & 0xff;
    out[i * 4 + 2] = (v >>> 16) & 0xff;
    out[i * 4 + 3] = (v >>> 24) & 0xff;
  }
  return out;
}

export function hchacha20(key, nonce16) {
  const x = new Uint32Array(16);
  for (let i = 0; i < 4; i++) x[i] = CHACHA_CONST[i];
  for (let i = 0; i < 8; i++) x[4 + i] = u32le(key, i * 4);
  for (let i = 0; i < 4; i++) x[12 + i] = u32le(nonce16, i * 4);
  doubleRounds(x);
  const out = new Uint8Array(32);
  const idx = [0, 1, 2, 3, 12, 13, 14, 15];
  for (let i = 0; i < 8; i++) {
    const v = x[idx[i]];
    out[i * 4] = v & 0xff;
    out[i * 4 + 1] = (v >>> 8) & 0xff;
    out[i * 4 + 2] = (v >>> 16) & 0xff;
    out[i * 4 + 3] = (v >>> 24) & 0xff;
  }
  return out;
}

function leToBig(bytes) {
  let n = 0n;
  for (let i = bytes.length - 1; i >= 0; i--) n = (n << 8n) | BigInt(bytes[i]);
  return n;
}

function bigToLe(n, len) {
  const out = new Uint8Array(len);
  for (let i = 0; i < len; i++) { out[i] = Number(n & 0xffn); n >>= 8n; }
  return out;
}

function poly1305(msg, key32) {
  const r = leToBig(key32.slice(0, 16)) & 0x0ffffffc0ffffffc0ffffffc0fffffffn;
  const s = leToBig(key32.slice(16, 32));
  const p = (1n << 130n) - 5n;
  let acc = 0n;
  for (let i = 0; i < msg.length; i += 16) {
    const chunk = msg.slice(i, i + 16);
    const b = new Uint8Array(chunk.length + 1);
    b.set(chunk);
    b[chunk.length] = 1;
    acc = ((acc + leToBig(b)) * r) % p;
  }
  return bigToLe((acc + s) & ((1n << 128n) - 1n), 16);
}

function pad16(n) {
  return (16 - (n % 16)) % 16;
}

export function aeadOpen(key, nonce12, sealed) {
  if (sealed.length < 16) throw new Error("sealed data is too short");
  const ct = sealed.slice(0, sealed.length - 16);
  const tag = sealed.slice(sealed.length - 16);
  const block0 = chachaBlock(key, 0, nonce12);
  const polyKey = block0.slice(0, 32);
  const lens = concat([
    bigToLe(0n, 8),
    bigToLe(BigInt(ct.length), 8),
  ]);
  const macData = concat([ct, new Uint8Array(pad16(ct.length)), lens]);
  const expected = poly1305(macData, polyKey);
  let diff = 0;
  for (let i = 0; i < 16; i++) diff |= expected[i] ^ tag[i];
  if (diff !== 0) throw new Error("decryption failed: wrong key or changed ciphertext");
  const out = new Uint8Array(ct.length);
  for (let off = 0, counter = 1; off < ct.length; off += 64, counter++) {
    const ks = chachaBlock(key, counter, nonce12);
    const n = Math.min(64, ct.length - off);
    for (let i = 0; i < n; i++) out[off + i] = ct[off + i] ^ ks[i];
  }
  return out;
}

// Open a KZC1 blob: KZC1 || nonce(24) || ciphertext || tag(16)
export function xchachaOpen(key, blob) {
  if (key.length !== 32) throw new Error("key must be 32 bytes");
  if (blob.length < 4 + 24 + 16) throw new Error("sealed blob is not KZC1");
  if (asciiChars(blob.slice(0, 4)) !== "KZC1") throw new Error("sealed blob is not KZC1");
  const nonce24 = blob.slice(4, 28);
  const subkey = hchacha20(key, nonce24.slice(0, 16));
  const nonce12 = new Uint8Array(12);
  nonce12.set(nonce24.slice(16, 24), 4);
  return aeadOpen(subkey, nonce12, blob.slice(28));
}

export async function sha256Hex(bytes) {
  const d = await crypto.subtle.digest("SHA-256", bytes);
  return bytesToHex(new Uint8Array(d));
}

// Fetch, verify and decrypt one KZPUB1 record.
export async function decodeRecord(rec, fetchFn = fetch) {
  const key = hexToBytes(rec.key);
  const url = rec.url || `${CF_BASE}/ipfs/${rec.cid}`;
  const res = await fetchFn(url);
  if (!res.ok) throw new Error(`GET ${url} -> HTTP ${res.status}`);
  if (typeof rec.sha256 !== "string" || !rec.sha256 || typeof rec.cipher_sha256 !== "string" || !rec.cipher_sha256) {
    throw new Error("missing integrity metadata");
  }
  const blob = new Uint8Array(await res.arrayBuffer());
  const cipherSha = await sha256Hex(blob);
  if (rec.cipher_sha256 !== cipherSha) {
    throw new Error("cipher sha256 mismatch");
  }
  const plain = xchachaOpen(key, blob);
  const plainSha = await sha256Hex(plain);
  if (rec.sha256 !== plainSha) throw new Error("plaintext sha256 mismatch");
  return { bytes: plain, sha256: plainSha, cipherSha, url };
}
