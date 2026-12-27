# Contributing to AcroRust Pro

Thank you for helping build a fast, open-source, offline-first PDF suite in Rust!

## Quick Setup
```bash
git clone [https://github.com/iyeanur6-cyber/acro-rust.git](https://github.com/iyeanur6-cyber/acro-rust.git)
cd acro-rust
mkdir -p libs
curl -L [https://github.com/bblanchon/pdfium-binaries/releases/latest/download/pdfium-linux-x64.tgz](https://github.com/bblanchon/pdfium-binaries/releases/latest/download/pdfium-linux-x64.tgz) | tar -xz -C libs/
cargo build --release
Guidelines
Keep dependencies minimal — prefer native Rust crates or widely installed CLI engines (qpdf, openssl, tesseract, gs).

Never commit .pdf, .p12, .pem, .p7s, or target/ files.

Open an issue before starting large architectural PRs.

Run cargo check --release before submitting a PR.
