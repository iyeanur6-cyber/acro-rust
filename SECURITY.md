# Security Policy

## Supported Versions
| Version | Supported |
| ------- | --------- |
| 1.4.x   | Yes       |
| < 1.4.0 | No        |

## Security Architecture & Controls

### 1. Transport & Identity (AcroShare)
- **Discovery:** Local subnet mDNS / DNS-SD (`mdns-sd`).
- **Transport & Encryption:** QUIC over UDP (`quinn`) with **TLS 1.3** (`rustls`).
- **Identity & Trust:** Self-signed X.509 device certificates (`rcgen`) with certificate-fingerprint trust pinning.
- **Pairing:** Unpaired peers require explicit user confirmation and optional 6-digit verification code matching before being trusted.

### 2. Quotas, Resource Exhaustion & Parser Hardening
- **Transfer Quotas (Sender & Receiver):**
  - Maximum items per transfer: `10,000`
  - Maximum individual file size: `10 GiB`
  - Maximum total transfer size: `25 GiB` (overflow-safe `checked_add`)
  - Maximum folder nesting depth: `64`
- **Bounded Enumeration:** `walk()` checks `MAX_ITEMS` during `read_dir()` iteration prior to sorting, preventing unbounded memory allocation on massive directories.
- **PDF & XML Dependency Fixes (v1.4.0):**
  - **`lopdf` `>= 0.42.0`:** Mitigates `RUSTSEC-2026-0187` (CVSS 7.5 stack overflow on deeply nested PDF objects).
  - **`quick-xml 0.30.0` removed:** Trimming unused `eframe` `accesskit` default features eliminated the transitive `zbus_xml` → `quick-xml 0.30.0` path, resolving `RUSTSEC-2026-0194` & `RUSTSEC-2026-0195` (CVSS 7.5).

### 3. Filesystem, Integrity & Symlink Safety
- **Exact Byte-Count & BLAKE3 Integrity:** Files are staged under `.ferrying`, hashed while streaming, and validated for exact EOF (`written == declared_size`) before committing.
- **Capability-Based Staging (`cap-std`):** Staging directories and files are created via `cap-std` directory handles relative to the destination root to block nested symlink escapes.
- **Atomic No-Overwrite Renames:**
  - **Linux:** `renameat2(AT_FDCWD, from, AT_FDCWD, to, RENAME_NOREPLACE)`
  - **macOS:** `renamex_np(from, to, RENAME_EXCL)`
  - **Windows:** `MoveFileExW(from, to, 0)` (no `MOVEFILE_REPLACE_EXISTING`)
  - **Other Unix:** Regular files use `hard_link` + `remove_file` with no overwrite-capable `rename()` fallback.
- **OS-Native Paths:** Uses `dirs::download_dir()` and `dirs::data_local_dir()` instead of hardcoded Unix subpaths.

## How Hardened Is AcroRust v1.4.0?
| Area | Status | Notes |
| ---- | ------ | ----- |
| Dependency CVEs (`cargo audit`) | Hardened | 0 known High-severity CVEs (`lopdf` upgraded, `quick-xml 0.30.0` removed) |
| Transport Encryption & Trust | Hardened | QUIC + TLS 1.3 + X.509 fingerprint pinning + 6-digit pairing |
| Transfer Quotas & Depth Limits | Hardened | Enforced on both sender & receiver; bounded `read_dir()` iteration |
| Staging Symlink Isolation | Strongly Hardened | `cap-std` handle-relative creation blocks nested symlink escapes |
| Overwrite Protection | Hardened | Kernel-level atomic no-replace on Linux, macOS, and Windows |
| OS-Native Storage Paths | Hardened | Uses `dirs::download_dir()` and `dirs::data_local_dir()` |
| Automated CI Security Scanning | Active | `rustfmt`, `clippy`, unit/loopback tests, and weekly `cargo audit` |

## Remaining Known Limitations
- **Per-Writer Capability Root:** `Dir::open_ambient_dir()` is opened per writer task rather than reusing a single destination handle established once per transfer.
- **Legacy Linux Kernels / Filesystems:** Filesystems or kernels lacking `renameat2(RENAME_NOREPLACE)` fail safely without overwriting existing files.
- **Rate Limiting:** Per-peer offer/pairing cooldowns and TTL cleanup for abandoned `.ferrying` files are planned for a future release.

## v1.4.1 Security Release Notes
- **Audit CI Permissions Fixed:** Added `contents: read` and `checks: write` to `.github/workflows/audit.yml` so automated vulnerability scans complete cleanly and report status checks on GitHub.
- **Verified Zero Known CVEs:** Dependency scan confirmed **0 known vulnerabilities** across 539 scanned crates (`lopdf 0.42.0`, `quick-xml 0.41.0`; vulnerable `quick-xml 0.30.0` removed via trimmed `eframe` features).
- **Code & Documentation Alignment:** Removed the redundant `dirs::download_dir()` wrapper in `src/main.rs`, documented external runtime dependencies (`QPDF`, `Ghostscript`, `Tesseract`, `OpenSSL`, `LibreOffice`), and aligned the published `v1.4.1` tag with the updated `README.md` and `SECURITY.md`.

## Reporting a Vulnerability
Please report security issues privately using **GitHub Security Advisories**:
https://github.com/iyeanur6-cyber/acro-rust/security/advisories/new
