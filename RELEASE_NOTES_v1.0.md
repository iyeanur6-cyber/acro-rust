# AcroRust v1.0 Release Notes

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
