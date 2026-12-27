<p align="center">
  <img src="assets/hero-demo.svg" alt="AcroRust v1.5.0 Demo" width="800" />
</p>

<p align="center">
  <img src="assets/acroshare-devices.svg" alt="AcroShare Cross-Platform LAN Sharing: Linux, Windows, macOS, Android" width="800" />
</p>


<div align="center">

# AcroRust Pro

**A blazing-fast, 100% offline, open-source Adobe Acrobat Pro alternative built in Rust.**

[![Release](https://img.shields.io/github/v/release/iyeanur6-cyber/acro-rust?color=dc2828&label=Release&style=for-the-badge)](https://github.com/iyeanur6-cyber/acro-rust/releases)
[![Rust](https://img.shields.io/badge/Built%20with-Rust-orange?logo=rust&style=for-the-badge)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue?style=for-the-badge)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Linux%20%7C%20Windows%20%7C%20macOS-1473e6?style=for-the-badge)](#-download--install)
[![Offline](https://img.shields.io/badge/Privacy-100%25%20Offline-2ea44f?style=for-the-badge)](#-why-acrorust-pro)

*Zero subscriptions. Zero telemetry. Zero cloud uploads. Starts in under 150ms.*

</div>

---

## Why AcroRust Pro?

| Metric | Adobe Acrobat Pro | **AcroRust Pro** |
| :--- | :---: | :---: |
| **Cold Startup** | ~3–6 sec | **< 0.15 sec** |
| **Idle RAM Usage** | ~400–900 MB | **~40–65 MB** |
| **Account / Cloud** | Required | **None (100% Offline)** |
| **Telemetry** | Yes | **Zero** |
| **Cost** | Paid Subscription | **Free & Open Source (MIT)** |

---

## RustyFiles AirDrop & Encrypted Sharing

AcroRust Pro includes **zero-cloud, local-network file sharing** so you can send PDFs directly to nearby laptops or phones over Wi-Fi without WhatsApp, Google Drive, email, or any external servers.

| Sharing Method | How It Works | Encryption / Security | Best For |
| :--- | :--- | :--- | :--- |
| **AcroShare (LAN P2P)** | mDNS / DNS-SD discovery (`mdns-sd`) + direct **QUIC** transfer (`quinn`) on a configurable/dynamic port | **TLS 1.3** (`rustls`), X.509 device certs, 6-digit pairing & **BLAKE3** verification | Fast, encrypted peer-to-peer drops on the same local network |
| **Encrypted `.acrolock` Export** | Packages any PDF into a password-protected `.pdf.acrolock` bundle via OpenSSL | **AES-256-CBC + PBKDF2 (100,000 iterations)** | Safe sharing over USB drives, Telegram, email, or public networks |

See [`docs/RUSTYFILES_AIRDROP.md`](docs/RUSTYFILES_AIRDROP.md) for full protocol details and usage.

---

## All Features

### Viewing & Reading
- **Continuous Vertical Scroll** with lazy viewport rendering (smooth even on 450+ page PDFs)
- **Browser-Style Multi-Tabs** — open and switch between multiple PDFs
- **True Light & Dark Theme Toggle** + one-click page color inversion
- **Direct Text Selection & Copy (`Ctrl+C`)** straight from the PDF canvas
- **Bengali & Unicode Font Support** (auto-loads system `Noto Sans Bengali`)
- **Thumbnails & Bookmarks (TOC)** — instant chapter jump, hover previews, and drag-and-drop page reordering
- **Cross-Page Search (`Ctrl+F`)** & **Undo (`Ctrl+Z`)**

### Editing, Forms & Annotations
- **E-Signature Pad** — draw and permanently stamp vector signatures
- **Freehand Pen & Vector Shapes** — Rectangle, Circle, and Arrow (saved directly to PDF vector streams)
- **Annotations** — Text Box, Highlight, Sticky Notes, and Green Checkmark
- **Interactive Fillable Forms (AcroForms)** — inspect, fill, and save Text Boxes and Checkboxes

### Security & Digital Signatures
- **Permanent Pixel-Level Redaction** — rasterizes and destroys underlying hidden text
- **Native Embedded PAdES Signatures** — injects `/ByteRange` + `/Contents` PKCS#7 hex directly into the PDF
- **X.509 / SHA-256 Digital IDs** — generate self-signed `.p12`/`.pem` certs, sign (`.p7s`), and verify integrity
- **RFC 3161 Trusted Timestamping (TSA)** — timestamp signatures via OpenSSL
- **AES-256 Encrypt & Unlock** — powered by `qpdf`

### Organize, OCR & Enterprise Tools
- **Organize Pages** — Rotate (90°), Delete, Split/Extract, Merge, Reorder
- **Offline OCR (Tesseract 5.5)** — extract English, Bengali, or mixed text offline (Copy / Save `.txt`)
- **Searchable PDF Generator** — embed an invisible selectable OCR text layer onto scanned PDFs
- **Compare Two PDFs (Diff)** — page-by-page line difference report
- **PDF/A-2b Archival Conversion & Preflight Check**
- **Batch Processing** — compress or watermark multiple PDFs in one click
- **Export & Convert** — PDF to DOCX / XLSX / PPTX (LibreOffice), PDF to PNG, Images to PDF
- **Direct Printing (CUPS / `lp`)** & **Accessibility Tagging** (`/MarkInfo` & `/StructTreeRoot`)

---

## Download & Install

### Option 1: Prebuilt Binaries (Recommended)
Download from the [**Releases Page**](https://github.com/iyeanur6-cyber/acro-rust/releases):
- **Linux (`x86_64`)**: `acro-rust-linux-x64.tar.gz`
- **Windows (`x86_64`)**: `acro-rust-windows-x64.zip`
- **macOS (`arm64`)**: `acro-rust-macos-arm64.tar.gz`

### Option 2: Build from Source (Linux / Ubuntu / Linux Mint)

    sudo apt update
    sudo apt install -y build-essential curl git pkg-config \
      libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
      libxkbcommon-dev libssl-dev libgtk-3-dev libfontconfig1-dev \
      fonts-noto-core qpdf ghostscript tesseract-ocr \
      tesseract-ocr-eng tesseract-ocr-ben openssl cups-client

    git clone https://github.com/iyeanur6-cyber/acro-rust.git
    cd acro-rust

    mkdir -p libs
    curl -L https://github.com/bblanchon/pdfium-binaries/releases/latest/download/pdfium-linux-x64.tgz | tar -xz -C libs/

    cargo build --release
    LC_ALL=C.UTF-8 LANG=C.UTF-8 ./target/release/acro-rust

---

## Tech Stack

- **UI Framework:** `eframe` / `egui`
- **PDF Rendering:** `pdfium-render` (Google PDFium)
- **PDF Manipulation:** `lopdf`
- **External Engines:** Tesseract 5.5 • QPDF • Ghostscript • OpenSSL • LibreOffice Headless

---

## Documentation

- [`CONTRIBUTING.md`](CONTRIBUTING.md) — Setup & contribution guidelines
- [`SECURITY.md`](SECURITY.md) — Offline-first security & encryption details
- [`docs/RUSTYFILES_AIRDROP.md`](docs/RUSTYFILES_AIRDROP.md) — Encrypted LAN & HTTP sharing guide

## License

Distributed under the **MIT License**. See [`LICENSE`](LICENSE) for details.

---

<div align="center">
  Made with Rust by <a href="https://github.com/iyeanur6-cyber">Yeanur Islam</a>
</div>

---

## Security & Hardening (v1.4.0)

AcroRust v1.4.0 incorporates end-to-end dependency, transport, and filesystem hardening:

- **Encrypted P2P Transport (AcroShare):** mDNS / DNS-SD discovery (`mdns-sd`) + QUIC over UDP (`quinn`) secured with **TLS 1.3** (`rustls`), self-signed X.509 device certs, fingerprint pinning, and 6-digit pairing confirmation.
- **Dependency Vulnerabilities Resolved:**
  - Upgraded `lopdf` to `0.42` (fixes `RUSTSEC-2026-0187` deeply nested PDF stack overflow).
  - Removed transitive `quick-xml 0.30.0` by trimming unused `eframe` `accesskit` default features (eliminates `RUSTSEC-2026-0194` & `RUSTSEC-2026-0195`).
- **Sender & Receiver Quotas:** Enforces `MAX_ITEMS = 10,000`, `MAX_FILE_BYTES = 10 GiB`, `MAX_TOTAL_BYTES = 25 GiB`, and `MAX_DEPTH = 64`. Directory enumeration bounds `read_dir()` iteration before sorting to prevent memory exhaustion.
- **Integrity & TOCTOU Protection:** Streaming writes enforce overflow-safe `checked_add` and exact EOF (`written == declared_size`) with **BLAKE3** verification. Staging directories/files use `cap-std` capability handles relative to the destination directory.
- **Atomic No-Overwrite Commits:** Uses kernel-level no-replace operations (`renameat2(RENAME_NOREPLACE)` on Linux, `renamex_np(RENAME_EXCL)` on macOS, `MoveFileExW(..., 0)` on Windows).
- **OS-Native Storage Paths:** Resolves Downloads and app data using `dirs::download_dir()` and `dirs::data_local_dir()`.

See [`SECURITY.md`](SECURITY.md) for the full security model, hardening score breakdown, and vulnerability reporting instructions.

---

## External Runtime Dependencies

Prebuilt binaries bundle the AcroRust executable and PDFium. Some optional features rely on external tools installed on your system:

| Tool | Used For | Linux (Debian/Ubuntu) | macOS (Homebrew) | Windows |
| :--- | :--- | :--- | :--- | :--- |
| **QPDF** | AES-256 encrypt & unlock | `sudo apt install qpdf` | `brew install qpdf` | Install from qpdf releases / winget |
| **Ghostscript** | PDF compression & rendering | `sudo apt install ghostscript` | `brew install ghostscript` | Install from ghostscript.com |
| **Tesseract** | Offline OCR (EN / BN) | `sudo apt install tesseract-ocr` | `brew install tesseract` | Install via UB Mannheim / winget |
| **OpenSSL** | `.acrolock` export & TSA | `sudo apt install openssl` | `brew install openssl` | Install via winget / OpenSSL build |
| **LibreOffice** | Office-to-PDF conversion | `sudo apt install libreoffice` | `brew install --cask libreoffice` | Install from libreoffice.org |

### v1.4.1 Security Release Notes
- **Clean Security Audit CI:** Added `permissions: { contents: read, checks: write }` to `.github/workflows/audit.yml` so `rustsec/audit-check` publishes GitHub Checks without permission errors (0 known vulnerabilities across 539 dependencies).
- **Native Path Cleanup:** Removed the duplicate `dirs::download_dir()` fallback in `src/main.rs`.
- **External Runtime Dependency Documentation:** Explicitly documented required optional system tools (`QPDF`, `Ghostscript`, `Tesseract`, `OpenSSL`, `LibreOffice`) across Linux, macOS, and Windows.
- **Release Tag Alignment:** Synchronized `README.md` and `SECURITY.md` directly on the tagged `v1.4.1` commit.

---

## Multilingual UI & On-Demand OCR Packs (v1.5.0)

AcroRust stays lightweight by shipping with **English** and **Bengali** built in, while letting you download **13 additional languages on demand** directly from GitHub—no `sudo` or rebuild required.

### Built-In Languages (Zero Download)
- **English (`en` / `eng`)** — UI & Offline OCR
- **Bengali (`bn` / `ben`)** — UI & Offline OCR

### Downloadable Language Packs (`Menu → Languages...`)
Click **Download** next to any language to fetch its translated UI strings (`ui.json`) from this repository and its fast OCR model (`.traineddata`) from `tesseract-ocr/tessdata_fast` into your OS-native data directory (`~/.local/share/acro-rust/langs/`):

| Language | Native Name | Code | OCR Model | Script Notes |
| :--- | :--- | :--- | :--- | :--- |
| German | Deutsch | `de` | `deu.traineddata` | Latin |
| Chinese | 中文 | `zh` | `chi_sim.traineddata` | Simplified Chinese |
| Japanese | 日本語 | `ja` | `jpn.traineddata` | Japanese |
| Russian | Русский | `ru` | `rus.traineddata` | Cyrillic |
| Spanish | Español | `es` | `spa.traineddata` | Latin |
| Portuguese | Português | `pt` | `por.traineddata` | Latin |
| Italian | Italiano | `it` | `ita.traineddata` | Latin |
| Arabic | العربية | `ar` | `ara.traineddata` | RTL |
| Greek | Ελληνικά | `el` | `ell.traineddata` | Greek |
| Latin | Latina | `la` | `lat.traineddata` | Latin |
| Hindi | हिन्दी | `hi` | `hin.traineddata` | Devanagari |
| Tamil | தமிழ் | `ta` | `tam.traineddata` | Tamil |
| Urdu | اردو | `ur` | `urd.traineddata` | RTL |

Once downloaded, click **Use** to switch the active UI language, and the new language automatically appears inside the **Offline OCR** selector (using Tesseract's `--tessdata-dir` flag).
## What's New in v1.0 — Adobe-Grade Digital Signature Verification

### Key Highlights
- **Indian Government PDF Digital Signature Verifier:** Automatically detects, cryptographically verifies, and renders Adobe Acrobat-style validation status for Indian e-District and CCA-signed PDFs.
- **On-Page Adobe-Style Stamp:** Displays a crisp white signature card over the PDF `/Rect` featuring a centered **deep green checkmark** (`#008020`), **black bottom border**, and cleanly clipped metadata (`Signature valid`, `Digitally Signed.`, `Name`, `Date`, `Reason`, `Location`) rendered directly over the tick.
- **Top Verification Banner:** Color-coded status banner (`Valid` / `Warning` / `Invalid`) with expandable OpenSSL diagnostic lines (`↳`) showing cryptographic integrity, CA chain status, and OCSP check results.
- **Browser-Compatible Export (`Save Validated Copy`):** Writes an incremental PDF `/AP /N` appearance update so validated copies display the exact Green Tick and signature metadata inside Chromium-based browsers (Brave, Chrome, etc.) without breaking the original PDF structure.

### Technical Details
- **CMS & Cryptographic Verification (`src/sig_verify.rs`):** Invokes `openssl cms -verify -binary -inform DER` against the exact `/ByteRange` content slice (`-noverify` for mathematical integrity, followed by `-CAfile` chain validation).
- **Embedded Indian CCA Trust Store (`assets/certs/cca_india_bundle.pem`):** Bundles 4 certificates via `include_bytes!`—including `CCA India 2022`, `Verasys CA 2022`, and `Verasys Sub CA 2022`—to validate genuine Indian e-District certificates offline/locally.
- **Issuer Lookup Fallback & Live OCSP:** When a PDF embeds only the leaf signer certificate, `check_revocation_ocsp()` resolves the matching issuer certificate from `cca_india_bundle.pem` by comparing `issuer=` and `subject=` DNs, then performs a live OCSP revocation query (e.g., `http://ocsp.vsign.in`) with a 5-second timeout (`-no_nonce`).
- **Metadata Extraction:** Extracts and formats `/M` (`D:YYYYMMDDHHmmSS...` → `DD-Mon-YYYY HH:mm:ss`), `/Reason`, and `/Location` directly from the signature dictionary alongside the signer's X.509 Common Name (`CN`).
- **Dual-Layer Rendering:**
  - **In-App (`src/main.rs`):** Draws the 6-point filled polygon checkmark centered at `sr.center()`, strokes the bottom border along `sr.bottom()`, and clips typography inside `sr` via `egui`.
  - **Saved PDF (`save_validated_copy()`):** Generates a matching vector PDF content stream inside an incremental update so external PDF viewers render the exact same stamp.

### Tested & Verified by Developer
- **Developer:** `iyeanur6-cyber`
- **Date:** December 27, 2026
- **Environment:** Linux (Rust `acro-rust v1.0`)
- **Test Document:** Genuine Indian e-District digitally signed PDF (redacted)
- **Verification Results:**
  - Cryptographic signature & message digest: **PASS**
  - Indian CCA certificate chain verification (`CCA India 2022` → `Verasys CA 2022` → `Verasys Sub CA 2022`): **PASS**
  - Live OCSP revocation check (`http://ocsp.vsign.in`): **PASS**
  - On-page AcroRust stamp rendering (deep green tick, black bottom border, full metadata): **PASS**
  - Incremental `/AP` export opened in **Brave Browser**: **PASS**
