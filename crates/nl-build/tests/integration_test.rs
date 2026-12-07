use nl_build::{execute_pipeline, run_compiled_binary, BuildError, BuildMode, BuildOptions};
use nl_config::{NlManifest, ProviderKind};
use nl_frontend::resolve_project;
use std::path::PathBuf;
use std::process::Command;

fn temp_workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl_compiler_it_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn end_to_end_multi_file_build_cache_and_run() {
    let dir = temp_workdir("multi_file");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("nl.toml"),
        r#"
[package]
name = "it_multi"
version = "0.1.0"
entry = "src/main.nl"

[llm]
provider = "mock"

[security]
allow_capabilities = ["clock"]
strict_capabilities = true
forbid_unsafe_rust = true

[dependencies]
math = "src/math.nl"
"#,
    )
    .unwrap();

    std::fs::write(
        dir.join("src/math.nl"),
        r#"
@module math
Define a public function square taking x as Int returning Int:
  Return x * x.
End function
"#,
    )
    .unwrap();

    std::fs::write(
        dir.join("src/main.nl"),
        r#"
@module main
@import "math" as math
In main:
  Create variable sq = math::square(9).
  Print "sq={sq}".
  Assert sq == 81 with message "square failed".
"#,
    )
    .unwrap();

    let (manifest, root, entry) = NlManifest::resolve(&dir, None).unwrap();
    let graph = resolve_project(&manifest, &root, &entry).unwrap();
    let opts = BuildOptions {
        mode: BuildMode::Build,
        use_cache: true,
        offline: false,
        release: false,
        out_dir_override: None,
    };

    // First build: parses 2 modules via MockProvider & compiles native binary
    let first = execute_pipeline(&graph, &manifest, &root, &opts)
        .await
        .expect("first build succeeds");
    assert_eq!(first.stats.modules_total, 2);
    assert_eq!(first.stats.modules_parsed_by_llm, 2);
    assert_eq!(first.stats.modules_from_cache, 0);
    let bin = first.binary_path.expect("binary produced");
    assert!(bin.exists());

    // Execute compiled binary and verify stdout + exit code
    let output = Command::new(&bin).output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("sq=81"), "unexpected stdout: {stdout}");

    let exit_code = run_compiled_binary(&bin, &[], &manifest.security).unwrap();
    assert_eq!(exit_code, 0);

    // Second build: hits IR cache and skips Cargo compilation
    let second = execute_pipeline(&graph, &manifest, &root, &opts)
        .await
        .expect("incremental build succeeds");
    assert_eq!(second.stats.modules_from_cache, 2);
    assert_eq!(second.stats.modules_parsed_by_llm, 0);
    assert!(second.stats.incremental_cargo_skipped);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn bounded_repair_loop_fixes_immutable_assignment() {
    let dir = temp_workdir("repair");
    let nl_path = dir.join("repair_demo.nl");
    // `counter` is declared immutable, then assigned -> MockProvider repair flips `mutable = true`!
    std::fs::write(
        &nl_path,
        r#"
In main:
  Create variable counter = 1.
  Set counter to counter + 4.
  Assert counter == 5 with message "repair failed".
"#,
    )
    .unwrap();

    let (mut manifest, root, entry) = NlManifest::resolve(&nl_path, None).unwrap();
    manifest.llm.provider = ProviderKind::Mock;
    manifest.llm.max_repair_attempts = 2;

    let graph = resolve_project(&manifest, &root, &entry).unwrap();
    let opts = BuildOptions {
        mode: BuildMode::Check,
        use_cache: false,
        offline: false,
        release: false,
        out_dir_override: None,
    };

    let artifact = execute_pipeline(&graph, &manifest, &root, &opts)
        .await
        .expect("repair loop should fix immutable assignment");
    assert!(artifact.stats.repair_attempts_used >= 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn security_policy_blocks_unpermitted_filesystem_write() {
    let dir = temp_workdir("sec_block");
    let nl_path = dir.join("blocked.nl");
    std::fs::write(
        &nl_path,
        r#"
In main:
  Write "secret" to file "evil.txt".
"#,
    )
    .unwrap();

    let (mut manifest, root, entry) = NlManifest::resolve(&nl_path, None).unwrap();
    manifest.llm.provider = ProviderKind::Mock;
    let graph = resolve_project(&manifest, &root, &entry).unwrap();
    let opts = BuildOptions {
        mode: BuildMode::Check,
        use_cache: false,
        offline: false,
        release: false,
        out_dir_override: None,
    };

    let err = execute_pipeline(&graph, &manifest, &root, &opts)
        .await
        .expect_err("default security policy must block FsWrite");
    match err {
        BuildError::Semantic(bag) => {
            assert!(bag.items.iter().any(|d| d.code == "E0401"));
        }
        other => panic!("expected semantic capability error, got: {other}"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}
