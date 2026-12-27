
fn format_pdf_date(raw: &str) -> String {
    let t = raw.trim().trim_start_matches("D:");
    if t.len() >= 14 {
        let yyyy = &t[0..4];
        let mm = &t[4..6];
        let dd = &t[6..8];
        let hh = &t[8..10];
        let mi = &t[10..12];
        let ss = &t[12..14];
        let mon = match mm {
            "01" => "Jan", "02" => "Feb", "03" => "Mar", "04" => "Apr",
            "05" => "May", "06" => "Jun", "07" => "Jul", "08" => "Aug",
            "09" => "Sep", "10" => "Oct", "11" => "Nov", "12" => "Dec",
            _ => mm,
        };
        return format!("{}-{}-{} {}:{}:{}", dd, mon, yyyy, hh, mi, ss);
    }
    raw.trim().to_string()
}

fn sig_dict_str(sig_dict: &Dictionary, key: &[u8]) -> Option<String> {
    sig_dict
        .get(key)
        .ok()
        .and_then(|o| o.as_str().ok())
        .map(|b| String::from_utf8_lossy(b).trim().to_string())
        .filter(|v| !v.is_empty())
}

use lopdf::{Dictionary, Document, Object};
use std::io::Write;
use std::path::Path;
use std::process::Command;
use tempfile::NamedTempFile;

/// Embedded official Indian CCA Root CA bundle (CCA India 2022 + CCA India 2022 SPL).
const CCA_INDIA_BUNDLE_PEM: &[u8] = include_bytes!("../assets/certs/cca_india_bundle.pem");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyStatus {
    /// Cryptographically valid, trusted CCA chain, not expired, not revoked, unmodified.
    Valid,
    /// Cryptographically valid, but CA chain is untrusted/incomplete or revocation is unknown.
    Warning,
    /// Signature invalid, document modified after signing, expired, or revoked.
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevocationStatus {
    Good,
    Revoked,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct SignatureReport {
    pub field_name: String,
    pub signer_cn: Option<String>,
    pub sign_date: Option<String>,
    pub reason: Option<String>,
    pub location: Option<String>,
    pub sub_filter: Option<String>,
    pub byte_range: [usize; 4],
    /// PDF /Rect [x1, y1, x2, y2] in user-space points (bottom-left origin), if present.
    pub rect: Option<[f32; 4]>,
    pub modified_after_signing: bool,
    pub revocation: RevocationStatus,
    pub status: VerifyStatus,
    pub summary: String,
    pub details: Vec<String>,
}

/// Write the embedded CCA India bundle to a temp file for OpenSSL.
fn write_embedded_cca_bundle() -> Result<NamedTempFile, String> {
    let mut f = NamedTempFile::new().map_err(|e| format!("Temp CA bundle error: {}", e))?;
    f.write_all(CCA_INDIA_BUNDLE_PEM)
        .map_err(|e| format!("Failed writing CA bundle: {}", e))?;
    f.flush()
        .map_err(|e| format!("Failed flushing CA bundle: {}", e))?;
    Ok(f)
}

/// Extract and verify all embedded digital signatures in a PDF file.
/// If `custom_ca_bundle` is `None`, the built-in Indian CCA 2022 Root CA bundle is used.
pub fn verify_pdf_signatures(
    pdf_path: &Path,
    custom_ca_bundle: Option<&Path>,
) -> Result<Vec<SignatureReport>, String> {
    let raw = std::fs::read(pdf_path)
        .map_err(|e| format!("Failed to read PDF bytes: {}", e))?;
    let doc = Document::load_mem(&raw)
        .map_err(|e| format!("Failed to parse PDF structure: {}", e))?;

    let embedded_ca = if custom_ca_bundle.is_none() {
        Some(write_embedded_cca_bundle()?)
    } else {
        None
    };
    let ca_path: Option<&Path> = custom_ca_bundle
        .or_else(|| embedded_ca.as_ref().map(|f| f.path()));

    let fields = extract_acroform_fields(&doc);
    let mut reports = Vec::new();

    for field_dict in fields {
        let is_sig = field_dict
            .get(b"FT")
            .and_then(|o| o.as_name())
            .map(|n| n == b"Sig")
            .unwrap_or(false);
        if !is_sig {
            continue;
        }

        let field_name = field_dict
            .get(b"T")
            .and_then(|o| o.as_str())
            .map(|b| String::from_utf8_lossy(b).to_string())
            .unwrap_or_else(|_| "Signature".to_string());

        let rect = extract_rect(field_dict);

        let sig_dict = match field_dict.get(b"V") {
            Ok(Object::Reference(vid)) => match doc.get_dictionary(*vid) {
                Ok(d) => d,
                Err(_) => continue,
            },
            Ok(Object::Dictionary(d)) => d,
            _ => continue,
        };

        reports.push(verify_single_signature(
            &raw,
            &field_name,
            rect,
            sig_dict,
            ca_path,
        ));
    }

    Ok(reports)
}

fn extract_acroform_fields(doc: &Document) -> Vec<&Dictionary> {
    let mut out = Vec::new();
    let acro_dict = match doc.catalog().and_then(|c| c.get(b"AcroForm")) {
        Ok(Object::Reference(id)) => doc.get_dictionary(*id).ok(),
        Ok(Object::Dictionary(d)) => Some(d),
        _ => None,
    };
    let Some(acro) = acro_dict else { return out };
    let Ok(fields) = acro.get(b"Fields").and_then(|o| o.as_array()) else {
        return out;
    };
    for field_ref in fields {
        if let Ok(fid) = field_ref.as_reference() {
            if let Ok(fd) = doc.get_dictionary(fid) {
                out.push(fd);
            }
        }
    }
    out
}

fn extract_rect(dict: &Dictionary) -> Option<[f32; 4]> {
    let arr = dict.get(b"Rect").and_then(|o| o.as_array()).ok()?;
    if arr.len() != 4 {
        return None;
    }
    let mut r = [0.0f32; 4];
    for (i, item) in arr.iter().enumerate() {
        r[i] = match item {
            Object::Real(v) => *v,
            Object::Integer(v) => *v as f32,
            _ => return None,
        };
    }
    Some(r)
}

fn verify_single_signature(
    raw: &[u8],
    field_name: &str,
    rect: Option<[f32; 4]>,
    sig_dict: &Dictionary,
    ca_bundle: Option<&Path>,
) -> SignatureReport {
    let sub_filter = sig_dict
        .get(b"SubFilter")
        .and_then(|o| o.as_name())
        .ok()
        .map(|n| String::from_utf8_lossy(n).to_string());

    let mut details = Vec::new();

    // 1. Parse /ByteRange [start1, len1, start2, len2]
    let br_arr = match sig_dict.get(b"ByteRange").and_then(|o| o.as_array()) {
        Ok(a) if a.len() == 4 => a,
        _ => {
            return err_report(
                field_name,
                sub_filter,
                [0; 4],
                rect,
                true,
                "Missing or malformed /ByteRange",
            );
        }
    };

    let mut br = [0usize; 4];
    for (i, item) in br_arr.iter().enumerate() {
        br[i] = item.as_i64().unwrap_or(0).max(0) as usize;
    }

    let end1 = br[0].saturating_add(br[1]);
    let end2 = br[2].saturating_add(br[3]);
    if end1 > raw.len() || end2 > raw.len() || end1 > br[2] {
        return err_report(
            field_name,
            sub_filter,
            br,
            rect,
            true,
            &format!("Invalid /ByteRange {:?} for PDF size {}", br, raw.len()),
        );
    }

    let modified_after_signing = end2 < raw.len();
    if modified_after_signing {
        details.push(format!(
            "Document modified after signing: {} trailing byte(s) outside /ByteRange.",
            raw.len() - end2
        ));
    }

    // 2. Extract /Contents DER bytes (strip trailing 0x00 padding)
    let mut der_bytes = match sig_dict.get(b"Contents").and_then(|o| o.as_str()) {
        Ok(b) => b.to_vec(),
        Err(_) => {
            return err_report(
                field_name,
                sub_filter,
                br,
                rect,
                modified_after_signing,
                "Missing /Contents signature bytes",
            );
        }
    };
    while der_bytes.last() == Some(&0) {
        der_bytes.pop();
    }

    // 3. Write signed byte range + DER signature to temp files
    let Ok(mut signed_data_file) = NamedTempFile::new() else {
        return err_report(field_name, sub_filter, br, rect, modified_after_signing, "Temp file error");
    };
    if signed_data_file.write_all(&raw[br[0]..end1]).is_err()
        || signed_data_file.write_all(&raw[br[2]..end2]).is_err()
        || signed_data_file.flush().is_err()
    {
        return err_report(field_name, sub_filter, br, rect, modified_after_signing, "Failed writing signed range");
    }

    let Ok(mut sig_file) = NamedTempFile::new() else {
        return err_report(field_name, sub_filter, br, rect, modified_after_signing, "Temp file error");
    };
    if sig_file.write_all(&der_bytes).is_err() || sig_file.flush().is_err() {
        return err_report(field_name, sub_filter, br, rect, modified_after_signing, "Failed writing DER signature");
    }

    let signer_cn = extract_signer_cn(sig_file.path());
    let sign_date = sig_dict_str(sig_dict, b"M").map(|d| format_pdf_date(&d));
    let reason = sig_dict_str(sig_dict, b"Reason");
    let location = sig_dict_str(sig_dict, b"Location");

    // 4. Mathematical integrity check (-noverify skips CA chain check)
    let math_out = Command::new("openssl")
        .args([
            "cms",
            "-verify",
            "-binary",
            "-inform",
            "DER",
            "-in",
            &sig_file.path().to_string_lossy(),
            "-content",
            &signed_data_file.path().to_string_lossy(),
            "-noverify",
            "-out",
            "/dev/null",
        ])
        .output();

    let math_ok = match math_out {
        Ok(o) if o.status.success() => {
            details.push("Cryptographic signature and message digest are valid.".to_string());
            true
        }
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            details.push(format!("Cryptographic verification failed: {}", err));
            false
        }
        Err(e) => {
            details.push(format!("Failed to run OpenSSL: {}", e));
            false
        }
    };

    if !math_ok || modified_after_signing {
        return SignatureReport {
            field_name: field_name.to_string(),
            signer_cn,
            sign_date: sign_date.clone(),
            reason: reason.clone(),
            location: location.clone(),
            sub_filter,
            byte_range: br,
            rect,
            modified_after_signing,
            revocation: RevocationStatus::Unknown,
            status: VerifyStatus::Invalid,
            summary: if !math_ok {
                "Invalid signature or tampered content".to_string()
            } else {
                "Document was modified after signing".to_string()
            },
            details,
        };
    }

    // 5. Trust chain check against Indian CCA Root CA bundle
    let Some(ca_path) = ca_bundle else {
        details.push("No CA trust bundle available.".to_string());
        return SignatureReport {
            field_name: field_name.to_string(),
            signer_cn,
            sign_date: sign_date.clone(),
            reason: reason.clone(),
            location: location.clone(),
            sub_filter,
            byte_range: br,
            rect,
            modified_after_signing: false,
            revocation: RevocationStatus::Unknown,
            status: VerifyStatus::Warning,
            summary: "Signature valid, CA trust unchecked".to_string(),
            details,
        };
    };

    let chain_out = Command::new("openssl")
        .args([
            "cms",
            "-verify",
            "-binary",
            "-inform",
            "DER",
            "-in",
            &sig_file.path().to_string_lossy(),
            "-content",
            &signed_data_file.path().to_string_lossy(),
            "-CAfile",
            &ca_path.to_string_lossy(),
            "-out",
            "/dev/null",
        ])
        .output();

    let chain_ok = match chain_out {
        Ok(o) if o.status.success() => {
            details.push("Trusted Indian CCA certificate chain verified.".to_string());
            true
        }
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            details.push(format!("CA chain verification incomplete or untrusted: {}", err));
            false
        }
        Err(e) => {
            details.push(format!("Failed to invoke OpenSSL chain verify: {}", e));
            false
        }
    };

    if !chain_ok {
        return SignatureReport {
            field_name: field_name.to_string(),
            signer_cn,
            sign_date: sign_date.clone(),
            reason: reason.clone(),
            location: location.clone(),
            sub_filter,
            byte_range: br,
            rect,
            modified_after_signing: false,
            revocation: RevocationStatus::Unknown,
            status: VerifyStatus::Warning,
            summary: "Valid signature, CA chain untrusted or incomplete".to_string(),
            details,
        };
    }

    // 6. Best-effort revocation status check (OCSP / CRL placeholder ready for network fetch)
    let revocation = check_revocation_ocsp(sig_file.path(), ca_path, &mut details);

    match revocation {
        RevocationStatus::Good => SignatureReport {
            field_name: field_name.to_string(),
            signer_cn,
            sign_date: sign_date.clone(),
            reason: reason.clone(),
            location: location.clone(),
            sub_filter,
            byte_range: br,
            rect,
            modified_after_signing: false,
            revocation,
            status: VerifyStatus::Valid,
            summary: "Signature valid and trusted".to_string(),
            details,
        },
        RevocationStatus::Revoked => SignatureReport {
            field_name: field_name.to_string(),
            signer_cn,
            sign_date: sign_date.clone(),
            reason: reason.clone(),
            location: location.clone(),
            sub_filter,
            byte_range: br,
            rect,
            modified_after_signing: false,
            revocation,
            status: VerifyStatus::Invalid,
            summary: "Signer certificate has been revoked".to_string(),
            details,
        },
        RevocationStatus::Unknown => SignatureReport {
            field_name: field_name.to_string(),
            signer_cn,
            sign_date: sign_date.clone(),
            reason: reason.clone(),
            location: location.clone(),
            sub_filter,
            byte_range: br,
            rect,
            modified_after_signing: false,
            revocation,
            status: VerifyStatus::Warning,
            summary: "Valid & trusted CCA chain; revocation status unknown".to_string(),
            details,
        },
    }
}

fn check_revocation_ocsp(
    sig_path: &Path,
    ca_path: &Path,
    details: &mut Vec<String>,
) -> RevocationStatus {
    // Extract all certificates from PKCS#7 DER as PEM blocks
    let certs_out = match Command::new("openssl")
        .args([
            "pkcs7",
            "-inform",
            "DER",
            "-in",
            &sig_path.to_string_lossy(),
            "-print_certs",
        ])
        .output()
    {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        _ => {
            details.push("Could not extract certificates for OCSP check.".to_string());
            return RevocationStatus::Unknown;
        }
    };

    // Split into individual PEM cert blocks
    let mut blocks = Vec::new();
    let mut cur = String::new();
    let mut in_cert = false;
    for line in certs_out.lines() {
        if line.contains("-----BEGIN CERTIFICATE-----") {
            in_cert = true;
            cur.clear();
        }
        if in_cert {
            cur.push_str(line);
            cur.push('\n');
        }
        if line.contains("-----END CERTIFICATE-----") && in_cert {
            in_cert = false;
            blocks.push(cur.clone());
        }
    }

    if blocks.is_empty() {
        details.push("No certificate found in PDF signature.".to_string());
        return RevocationStatus::Unknown;
    }

    let Ok(mut leaf_file) = NamedTempFile::new() else {
        details.push("Temp file error during OCSP check.".to_string());
        return RevocationStatus::Unknown;
    };
    if leaf_file.write_all(blocks[0].as_bytes()).is_err() || leaf_file.flush().is_err() {
        details.push("Failed writing leaf cert for OCSP check.".to_string());
        return RevocationStatus::Unknown;
    }

    // Use embedded issuer cert if present; otherwise search cca_india_bundle.pem
    let issuer_pem = if blocks.len() >= 2 {
        blocks[1].clone()
    } else {
        let leaf_issuer = Command::new("openssl")
            .args(["x509", "-in", &leaf_file.path().to_string_lossy(), "-noout", "-issuer"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).replace("issuer=", "").trim().to_string())
            .unwrap_or_default();

        let bundle = std::fs::read_to_string(ca_path).unwrap_or_default();
        let mut found = None;
        let mut cur = String::new();
        let mut in_c = false;
        for line in bundle.lines() {
            if line.contains("-----BEGIN CERTIFICATE-----") {
                in_c = true;
                cur.clear();
            }
            if in_c {
                cur.push_str(line);
                cur.push('\n');
            }
            if line.contains("-----END CERTIFICATE-----") && in_c {
                in_c = false;
                if let Ok(mut tf) = NamedTempFile::new() {
                    if tf.write_all(cur.as_bytes()).is_ok() && tf.flush().is_ok() {
                        let subj = Command::new("openssl")
                            .args(["x509", "-in", &tf.path().to_string_lossy(), "-noout", "-subject"])
                            .output()
                            .ok()
                            .map(|o| String::from_utf8_lossy(&o.stdout).replace("subject=", "").trim().to_string())
                            .unwrap_or_default();
                        if !leaf_issuer.is_empty() && subj == leaf_issuer {
                            found = Some(cur.clone());
                            break;
                        }
                    }
                }
            }
        }
        match found {
            Some(pem) => pem,
            None => {
                details.push("Issuer certificate not found in PDF or CCA bundle; skipping OCSP query.".to_string());
                return RevocationStatus::Unknown;
            }
        }
    };

    let Ok(mut issuer_file) = NamedTempFile::new() else {
        details.push("Temp file error during OCSP check.".to_string());
        return RevocationStatus::Unknown;
    };
    if issuer_file.write_all(issuer_pem.as_bytes()).is_err() || issuer_file.flush().is_err() {
        details.push("Failed writing issuer cert for OCSP check.".to_string());
        return RevocationStatus::Unknown;
    }

    // Read OCSP URL from leaf cert's AIA extension
    let uri_out = Command::new("openssl")
        .args([
            "x509",
            "-in",
            &leaf_file.path().to_string_lossy(),
            "-noout",
            "-ocsp_uri",
        ])
        .output();

    let ocsp_url = match uri_out {
        Ok(o) if o.status.success() => {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        }
        _ => String::new(),
    };

    if ocsp_url.is_empty() {
        details.push("No OCSP responder URL present in signer certificate.".to_string());
        return RevocationStatus::Unknown;
    }

    // Query OCSP responder with 5s timeout
    let ocsp_out = Command::new("openssl")
        .args([
            "ocsp",
            "-issuer",
            &issuer_file.path().to_string_lossy(),
            "-cert",
            &leaf_file.path().to_string_lossy(),
            "-url",
            &ocsp_url,
            "-CAfile",
            &ca_path.to_string_lossy(),
            "-timeout",
            "5",
            "-no_nonce",
        ])
        .output();

    match ocsp_out {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout).to_lowercase();
            if stdout.contains(": good") {
                details.push(format!("OCSP check passed ({})", ocsp_url));
                RevocationStatus::Good
            } else if stdout.contains(": revoked") {
                details.push(format!("OCSP reported certificate REVOKED ({})", ocsp_url));
                RevocationStatus::Revoked
            } else {
                details.push(format!("OCSP status indeterminate ({})", ocsp_url));
                RevocationStatus::Unknown
            }
        }
        Err(e) => {
            details.push(format!("OCSP query failed (offline or blocked): {}", e));
            RevocationStatus::Unknown
        }
    }
}

fn extract_signer_cn(sig_path: &Path) -> Option<String> {
    let out = Command::new("openssl")
        .args([
            "pkcs7",
            "-inform",
            "DER",
            "-in",
            &sig_path.to_string_lossy(),
            "-print_certs",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if let Some(idx) = line.find("CN = ") {
            return Some(line[idx + 5..].trim().to_string());
        }
        if let Some(idx) = line.find("CN=") {
            return Some(
                line[idx + 3..]
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string(),
            );
        }
    }
    None
}

fn err_report(
    field_name: &str,
    sub_filter: Option<String>,
    byte_range: [usize; 4],
    rect: Option<[f32; 4]>,
    modified_after_signing: bool,
    msg: &str,
) -> SignatureReport {
    SignatureReport {
        field_name: field_name.to_string(),
        signer_cn: None,
        sign_date: None,
        reason: None,
        location: None,
        sub_filter,
        byte_range,
        rect,
        modified_after_signing,
        revocation: RevocationStatus::Unknown,
        status: VerifyStatus::Invalid,
        summary: msg.to_string(),
        details: vec![msg.to_string()],
    }
}

/// Append an incremental update to a signed PDF that replaces the signature widget's
/// visual appearance (/AP /N) with a baked-in Green Tick + "Signature Valid" graphic,
/// so browsers (Brave, Chrome, Firefox) display the green tick without touching the
/// original signed /ByteRange bytes.
pub fn save_validated_copy(
    pdf_path: &Path,
    out_path: &Path,
    report: &SignatureReport,
) -> Result<(), String> {
    if report.status != VerifyStatus::Valid {
        return Err("Can only bake a Green Tick for a fully verified Valid signature.".to_string());
    }
    let rect = report
        .rect
        .ok_or_else(|| "Signature field has no /Rect coordinates.".to_string())?;
    let w = (rect[2] - rect[0]).abs().max(120.0);
    let h = (rect[3] - rect[1]).abs().max(40.0);

    let mut raw = std::fs::read(pdf_path)
        .map_err(|e| format!("Failed to read PDF: {}", e))?;
    let doc = Document::load_mem(&raw)
        .map_err(|e| format!("Failed to parse PDF: {}", e))?;

    // Find the signature widget object ID matching report.field_name
    let acro_dict = match doc.catalog().and_then(|c| c.get(b"AcroForm")) {
        Ok(Object::Reference(id)) => doc.get_dictionary(*id).ok(),
        Ok(Object::Dictionary(d)) => Some(d),
        _ => None,
    }
    .ok_or_else(|| "No /AcroForm found in PDF.".to_string())?;

    let fields = acro_dict
        .get(b"Fields")
        .and_then(|o| o.as_array())
        .map_err(|_| "No /Fields array in /AcroForm.".to_string())?;

    let mut sig_widget_id = None;
    for fref in fields {
        if let Ok(fid) = fref.as_reference() {
            if let Ok(fd) = doc.get_dictionary(fid) {
                let is_sig = fd
                    .get(b"FT")
                    .and_then(|o| o.as_name())
                    .map(|n| n == b"Sig")
                    .unwrap_or(false);
                if !is_sig {
                    continue;
                }
                let name = fd
                    .get(b"T")
                    .and_then(|o| o.as_str())
                    .map(|b| String::from_utf8_lossy(b).to_string())
                    .unwrap_or_else(|_| "Signature".to_string());
                if name == report.field_name {
                    sig_widget_id = Some(fid);
                    break;
                }
            }
        }
    }
    let widget_id = sig_widget_id.ok_or_else(|| "Signature widget object not found.".to_string())?;

    // Locate the previous xref offset (startxref) for the incremental trailer /Prev
    let raw_str = String::from_utf8_lossy(&raw);
    let prev_xref = raw_str
        .rfind("startxref")
        .and_then(|pos| raw_str[pos + 9..].lines().find(|l| !l.trim().is_empty()))
        .and_then(|l| l.trim().parse::<usize>().ok())
        .ok_or_else(|| "Could not locate startxref in PDF.".to_string())?;

    let root_id = doc
        .trailer
        .get(b"Root")
        .and_then(|o| o.as_reference())
        .map_err(|_| "Could not locate trailer /Root.".to_string())?;

    let new_ap_id = doc.max_id + 1;
    let new_size = new_ap_id + 1;
    let signer = report.signer_cn.as_deref().unwrap_or("Verified Signer");
    // Escape parentheses for PDF literal string
    let safe_signer = signer.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");

    // Build Form XObject stream drawing a clean Green Tick + "Signature Valid"
    // Exact Adobe Acrobat-style white card + bold outlined Green Tick + full metadata lines
    let esc = |t: &str| t.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
    let s_date = esc(report.sign_date.as_deref().unwrap_or("N/A"));
    let s_reason = esc(report.reason.as_deref().unwrap_or("[REDACTED]"));
    let s_loc = esc(report.location.as_deref().unwrap_or(""));

    let mut lines_pdf = format!(
        "BT /F1 {b_sz:.2} Tf 0.08 0.08 0.08 rg 2 {ty2:.2} Td (Digitally Signed.) Tj \
         0 -{lead:.2} Td (Name: {safe_signer}) Tj \
         0 -{lead:.2} Td (Date: {s_date}) Tj \
         0 -{lead:.2} Td (Reason: {s_reason}) Tj ",
        b_sz = (h * 0.115).clamp(5.2, 7.6),
        ty2 = h * 0.56,
        lead = (h * 0.135).max(5.8),
        safe_signer = safe_signer,
        s_date = s_date,
        s_reason = s_reason,
    );
    if !s_loc.is_empty() {
        lines_pdf.push_str(&format!(
            "0 -{lead:.2} Td (Location: {s_loc}) Tj ",
            lead = (h * 0.135).max(5.8),
            s_loc = s_loc
        ));
    }
    lines_pdf.push_str("ET\n");

    let s = w.min(h) * 0.44;
    let cx = w * 0.50;
    let cy = h * 0.50;
    let stream_body = format!(
        "q\n\
         1 1 1 rg\n\
         0 0 {w:.2} {h:.2} re f\n\
         0.00 0.50 0.13 rg 0.00 0.31 0.07 RG 0.6 w\n\
         {p0x:.2} {p0y:.2} m {p1x:.2} {p1y:.2} l {p2x:.2} {p2y:.2} l {p3x:.2} {p3y:.2} l {p4x:.2} {p4y:.2} l {p5x:.2} {p5y:.2} l h B\n\
         0 0 0 RG 1.0 w 0 0.5 m {w:.2} 0.5 l S\n\
         BT /F1 {t_sz:.2} Tf 0.05 0.05 0.05 rg 2 {ty1:.2} Td (Signature valid) Tj ET\n\
         {lines_pdf}\
         Q\n",
        w = w,
        h = h,
        p0x = cx - s * 0.65, p0y = cy - s * 0.04,
        p1x = cx - s * 0.14, p1y = cy - s * 0.56,
        p2x = cx + s * 0.70, p2y = cy + s * 0.56,
        p3x = cx + s * 0.52, p3y = cy + s * 0.68,
        p4x = cx - s * 0.14, p4y = cy - s * 0.22,
        p5x = cx - s * 0.48, p5y = cy + s * 0.12,
        t_sz = (h * 0.215).clamp(8.0, 12.0),
        ty1 = h * 0.74,
        lines_pdf = lines_pdf,
    );

    if !raw.ends_with(b"\n") {
        raw.push(b'\n');
    }

    // Serialize updated widget dictionary referencing the new /AP /N Form XObject
    let mut widget_dict = doc
        .get_dictionary(widget_id)
        .map_err(|_| "Failed to clone signature widget dict.".to_string())?
        .clone();
    widget_dict.set(
        "AP",
        lopdf::dictionary! { "N" => Object::Reference((new_ap_id, 0)) },
    );

    let ap_obj_offset = raw.len();
    let ap_obj = format!(
        "{} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> /Length {} >>\nstream\n{}endstream\nendobj\n",
        new_ap_id,
        w,
        h,
        stream_body.len(),
        stream_body
    );
    raw.extend_from_slice(ap_obj.as_bytes());

    let widget_obj_offset = raw.len();
    let mut widget_bytes = Vec::new();
    let _ = widget_bytes.write_all(format!("{} {} obj\n", widget_id.0, widget_id.1).as_bytes());
    let _ = widget_bytes.write_all(&format!("{:?}", Object::Dictionary(widget_dict)).into_bytes());
    let _ = widget_bytes.write_all(b"\nendobj\n");
    raw.extend_from_slice(&widget_bytes);

    let xref_offset = raw.len();
    let trailer = format!(
        "xref\n{wid} 1\n{woff:010} {wgen:05} n \n{aid} 1\n{aoff:010} 00000 n \ntrailer\n<< /Size {size} /Root {rid} {rgen} R /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n",
        wid = widget_id.0,
        woff = widget_obj_offset,
        wgen = widget_id.1,
        aid = new_ap_id,
        aoff = ap_obj_offset,
        size = new_size,
        rid = root_id.0,
        rgen = root_id.1,
        prev = prev_xref,
        xref = xref_offset,
    );
    raw.extend_from_slice(trailer.as_bytes());

    std::fs::write(out_path, &raw)
        .map_err(|e| format!("Failed to write validated PDF: {}", e))?;
    Ok(())
}
