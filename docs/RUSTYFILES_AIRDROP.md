# AcroShare — Local Peer-to-Peer File Sharing

AcroRust Pro includes zero-cloud local sharing (`crates/acro-share`) so you can send PDFs directly to nearby devices on the same Wi-Fi network without WhatsApp, Google Drive, or email.

## Protocol & Architecture

- **Discovery:** mDNS / DNS-SD (`mdns-sd`) on the local subnet.
- **Transport:** QUIC over UDP (`quinn`) on a configurable/dynamic port.
- **Encryption:** TLS 1.3 (`rustls`) with self-signed X.509 device certificates (`rcgen`) and certificate-fingerprint trust pinning.
- **Pairing:** Six-digit verification code confirmation before trusting a peer.
- **Integrity & Resume:** Per-file **BLAKE3** verification, `.ferrying` staging files, and offset-based resume for interrupted transfers.

## Security Controls & Quotas

- **Transfer Limits** (enforced on both sender and receiver):
  - Maximum items per transfer: `10,000`
  - Maximum individual file size: `10 GiB`
  - Maximum total transfer size: `25 GiB`
- **Byte-Count Validation:** Streaming writes enforce `written <= declared_size` using `checked_add`, and EOF requires `written == declared_size`.
- **Overwrite Protection:** Regular files are committed atomically via `hard_link` + `remove_file` (`move_no_replace`) with numbered fallback names (`name (2).ext`).
- **Path & Symlink Safety:** Path traversal components are rejected, filenames are NFC-normalized, and staging path components are checked to prevent following nested symlinks.

> **Note:** The previous UDP broadcast / TCP (`47890`/`47891`) and one-time HTTP (`47900`) sharing modes are not part of the current `acro-share` implementation.

## Encrypted `.acrolock` Export

For sharing over USB drives, Telegram, or email, AcroRust Pro can export a password-protected `.pdf.acrolock` bundle using **AES-256-CBC + PBKDF2 (100,000 iterations)** via OpenSSL.
