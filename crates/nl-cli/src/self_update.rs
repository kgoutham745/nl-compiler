use anyhow::{bail, Context, Result};
use colored::Colorize;
use nl_ir::IR_SCHEMA_VERSION;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const GITHUB_REPO: &str = "kgoutham745/nl-compiler";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

/// Cleans up any leftover `.old` executable from a previous Windows self-update.
pub fn cleanup_stale_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        let old = old_backup_path(&exe);
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
}

pub async fn run_version_cmd(check_remote: bool, json: bool) -> Result<()> {
    let rustc_ver = Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

    let latest_info = if check_remote {
        Some(fetch_release(None).await?)
    } else {
        None
    };

    let update_available = latest_info
        .as_ref()
        .map(|r| is_newer_version(CURRENT_VERSION, &r.tag_name))
        .unwrap_or(false);

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "name": "nlc",
                "version": CURRENT_VERSION,
                "ir_schema_version": IR_SCHEMA_VERSION,
                "target": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
                "rustc": rustc_ver,
                "latest_tag": latest_info.as_ref().map(|r| &r.tag_name),
                "update_available": if check_remote { Some(update_available) } else { None },
            }))?
        );
        return Ok(());
    }

    println!(
        "nlc {} ({}-{}, IR schema {})",
        CURRENT_VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH,
        IR_SCHEMA_VERSION
    );
    if let Some(rv) = rustc_ver {
        println!("host: {rv}");
    }
    if let Some(rel) = latest_info {
        if update_available {
            println!(
                "{} {} is available (run `nlc update` to install; {})",
                "Update:".yellow().bold(),
                rel.tag_name,
                rel.html_url
            );
        } else {
            println!("{} up to date (latest: {})", "Status:".green().bold(), rel.tag_name);
        }
    }
    Ok(())
}

pub async fn run_update_cmd(check_only: bool, tag: Option<&str>, force: bool) -> Result<()> {
    let target_desc = tag.unwrap_or("latest");
    eprintln!(
        "   {} GitHub Releases ({GITHUB_REPO}, {target_desc})...",
        "Checking".cyan().bold()
    );
    let release = fetch_release(tag).await?;
    let newer = is_newer_version(CURRENT_VERSION, &release.tag_name);

    if !newer && !force && tag.is_none() {
        println!(
            "{} nlc v{} is already up to date (latest release: {})",
            "Up to date".green().bold(),
            CURRENT_VERSION,
            release.tag_name
        );
        return Ok(());
    }

    let asset_name = expected_asset_name()?;
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == asset_name)
        .with_context(|| {
            format!(
                "release `{}` does not contain asset `{asset_name}`",
                release.tag_name
            )
        })?;

    if check_only {
        println!(
            "{} {} -> {} ({} bytes, {})",
            if newer {
                "Update available".yellow().bold()
            } else {
                "Release matched".cyan().bold()
            },
            format!("v{CURRENT_VERSION}"),
            release.tag_name,
            asset.size,
            release.html_url
        );
        return Ok(());
    }

    let exe_path = std::env::current_exe().context("cannot determine current nlc path")?;
    eprintln!(
        " {} `{}` ({} bytes)...",
        "Downloading".cyan().bold(),
        asset.name,
        asset.size
    );

    let client = build_http_client(120)?;
    let bytes = client
        .get(&asset.browser_download_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    // Verify SHA-256 digest if provided by GitHub Release metadata
    if let Some(digest_str) = &asset.digest {
        if let Some(expected_hex) = digest_str.strip_prefix("sha256:") {
            let mut hasher = Sha256::new();
            hasher.update(&bytes);
            let actual_hex = hex::encode(hasher.finalize());
            if !actual_hex.eq_ignore_ascii_case(expected_hex) {
                bail!(
                    "SHA-256 checksum mismatch for `{}` (expected {expected_hex}, got {actual_hex})",
                    asset.name
                );
            }
            eprintln!("    {} SHA-256 checksum matches", "Verified".green().bold());
        }
    }

    replace_executable(&exe_path, &bytes)?;

    println!(
        "{} nlc -> {} ({})",
        "Updated".green().bold(),
        release.tag_name,
        exe_path.display()
    );
    Ok(())
}

pub fn expected_asset_name() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("nlc.exe"),
        ("linux", "x86_64") => Ok("nlc-linux-x86_64"),
        (os, arch) => bail!(
            "no prebuilt binary for `{os}-{arch}`; install from source via `cargo install --git https://github.com/{GITHUB_REPO}.git nl-cli`"
        ),
    }
}

async fn fetch_release(tag: Option<&str>) -> Result<GitHubRelease> {
    let url = match tag {
        Some(t) => format!("https://api.github.com/repos/{GITHUB_REPO}/releases/tags/{t}"),
        None => format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest"),
    };
    let client = build_http_client(30)?;
    let resp = client.get(&url).send().await?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        bail!("GitHub Releases API returned HTTP {status}: {body}");
    }
    resp.json::<GitHubRelease>()
        .await
        .context("failed to decode GitHub release metadata")
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("nlc/{CURRENT_VERSION}"))
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(Into::into)
}

fn replace_executable(exe_path: &Path, new_bytes: &[u8]) -> Result<()> {
    let parent = exe_path
        .parent()
        .context("executable path has no parent directory")?;
    let new_path = parent.join(".nlc.update.tmp");
    let old_path = old_backup_path(exe_path);

    std::fs::write(&new_path, new_bytes)
        .with_context(|| format!("failed to write staged binary `{}`", new_path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&new_path, perms)?;
    }

    if old_path.exists() {
        let _ = std::fs::remove_file(&old_path);
    }

    // Rename running binary out of the way (required on Windows, safe on Unix)
    if let Err(e) = std::fs::rename(exe_path, &old_path) {
        let _ = std::fs::remove_file(&new_path);
        return Err(e).with_context(|| {
            format!(
                "failed to move current binary `{}` to `{}`",
                exe_path.display(),
                old_path.display()
            )
        });
    }

    if let Err(e) = std::fs::rename(&new_path, exe_path) {
        // Attempt rollback if final rename fails
        let _ = std::fs::rename(&old_path, exe_path);
        let _ = std::fs::remove_file(&new_path);
        return Err(e).with_context(|| {
            format!(
                "failed to install new binary to `{}`",
                exe_path.display()
            )
        });
    }

    // Best-effort cleanup of backup (on Windows it will be cleaned on next invocation)
    let _ = std::fs::remove_file(&old_path);
    Ok(())
}

fn old_backup_path(exe_path: &Path) -> PathBuf {
    let name = exe_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("nlc");
    exe_path.with_file_name(format!("{name}.old"))
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches('v').split('-').next()?;
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(c), Some(n)) => n > c,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_works() {
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.9", "v0.2.0"));
        assert!(is_newer_version("0.9.9", "v1.0.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
    }

    #[test]
    fn atomic_replace_updates_binary_in_temp_dir() {
        let dir = std::env::temp_dir().join("nlc_self_update_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("nlc.exe");
        std::fs::write(&target, b"old-bytes").unwrap();

        replace_executable(&target, b"new-bytes").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new-bytes");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
