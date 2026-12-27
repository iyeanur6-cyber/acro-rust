use std::io::Write;
use std::path::Path;
use std::process::Command;
use tempfile::NamedTempFile;

/// Write a secret to a unique, owner-only temp file (auto-deleted on drop).
pub(crate) fn write_secret_temp(secret: &str) -> Result<NamedTempFile, String> {
    let mut f = NamedTempFile::new().map_err(|e| format!("Failed to create temp file: {}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o600);
        f.as_file()
            .set_permissions(perms)
            .map_err(|e| format!("Failed to set temp file permissions: {}", e))?;
    }
    f.write_all(secret.as_bytes())
        .map_err(|e| format!("Failed to write secret: {}", e))?;
    f.flush().map_err(|e| format!("Failed to flush secret: {}", e))?;
    Ok(f)
}

/// Decrypt a PDF with qpdf using a secure password file (no CLI arg leak).
pub fn qpdf_decrypt(input: &Path, output: &Path, password: &str) -> Result<(), String> {
    let pw_file = write_secret_temp(password)?;
    let status = Command::new("qpdf")
        .arg(format!("--password-file={}", pw_file.path().display()))
        .arg("--decrypt")
        .arg(input)
        .arg(output)
        .status()
        .map_err(|e| format!("Failed to run qpdf: {}", e))?;

    if status.success() {
        Ok(())
    } else {
        Err("Decryption failed. Check the password and ensure qpdf is installed.".to_string())
    }
}

/// Encrypt a PDF with AES-256 via qpdf using a secure password file (no CLI arg leak).
pub fn qpdf_encrypt_aes256(input: &Path, output: &Path, user_password: &str) -> Result<(), String> {
    let user_pw_file = write_secret_temp(user_password)?;
    // Generate a separate strong random owner password using OpenSSL rand
    let rand_out = Command::new("openssl")
        .args(["rand", "-base64", "24"])
        .output()
        .map_err(|e| format!("Failed to generate owner password: {}", e))?;
    if !rand_out.status.success() || rand_out.stdout.is_empty() {
        return Err("Owner password generation failed.".to_string());
    }
    let owner_pw = String::from_utf8_lossy(&rand_out.stdout).trim().to_string();
    let owner_pw_file = write_secret_temp(&owner_pw)?;

    let status = Command::new("qpdf")
        .arg("--encrypt")
        .arg(format!("@{}", user_pw_file.path().display()))
        .arg(format!("@{}", owner_pw_file.path().display()))
        .arg("256")
        .arg("--")
        .arg(input)
        .arg(output)
        .status()
        .map_err(|e| format!("Failed to run qpdf: {}", e))?;

    if status.success() {
        Ok(())
    } else {
        Err("Encryption failed. Ensure qpdf is installed.".to_string())
    }
}

/// Generate a password-protected RSA private key + self-signed cert (no `-nodes` unencrypted key).
pub fn generate_digital_id(
    key_out: &Path,
    cert_out: &Path,
    p12_out: &Path,
    common_name: &str,
    password: &str,
) -> Result<(), String> {
    let pw_file = write_secret_temp(password)?;
    let pass_arg = format!("file:{}", pw_file.path().display());

    let gen_status = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-aes256",
            "-keyout",
            &key_out.to_string_lossy(),
            "-out",
            &cert_out.to_string_lossy(),
            "-days",
            "365",
            "-subj",
            &format!("/CN={}", common_name),
            "-passout",
            &pass_arg,
        ])
        .status()
        .map_err(|e| format!("Failed to invoke OpenSSL req: {}", e))?;

    if !gen_status.success() {
        return Err("Failed to generate encrypted key/certificate.".to_string());
    }

    let p12_status = Command::new("openssl")
        .args([
            "pkcs12",
            "-export",
            "-out",
            &p12_out.to_string_lossy(),
            "-inkey",
            &key_out.to_string_lossy(),
            "-in",
            &cert_out.to_string_lossy(),
            "-passin",
            &pass_arg,
            "-passout",
            &pass_arg,
        ])
        .status()
        .map_err(|e| format!("Failed to invoke OpenSSL pkcs12: {}", e))?;

    if p12_status.success() {
        Ok(())
    } else {
        Err("Failed to export PKCS#12 (.p12) bundle.".to_string())
    }
}

/// Sign a file with OpenSSL CMS (DER) using a password-protected private key via a 0600 temp file.
pub fn openssl_sign_cms(
    input: &Path,
    cert: &Path,
    key: &Path,
    out_sig: &Path,
    password: &str,
) -> Result<(), String> {
    let pw_file = write_secret_temp(password)?;
    let pass_arg = format!("file:{}", pw_file.path().display());

    let status = Command::new("openssl")
        .args([
            "cms",
            "-sign",
            "-binary",
            "-md",
            "sha256",
            "-in",
            &input.to_string_lossy(),
            "-signer",
            &cert.to_string_lossy(),
            "-inkey",
            &key.to_string_lossy(),
            "-passin",
            &pass_arg,
            "-out",
            &out_sig.to_string_lossy(),
            "-outform",
            "DER",
        ])
        .status()
        .map_err(|e| format!("Failed to invoke OpenSSL cms: {}", e))?;

    if status.success() {
        Ok(())
    } else {
        Err("OpenSSL signing failed (check key password and certificate).".to_string())
    }
}
