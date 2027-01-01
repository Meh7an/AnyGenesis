//! Packs this host's bundle (from `cargo xtask toolchain`) into a release download: the bundle,
//! THIRD-PARTY-NOTICES.txt and our licences are staged in target/dist/anygenesis-<version>-
//! <host>/, then turned into the Windows installer (Inno Setup 7, packaging/windows/), the
//! Linux AppImage (appimagetool, packaging/linux/) or the macOS disk image holding an ad-hoc
//! signed AnyGenesis.app (packaging/macos/), its SHA-256 in target/dist/SHA256SUMS.
//! Nothing here is committed or uploaded; publishing is a separate, manual step
//! (docs/RELEASE.md).

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use anygenesis_patch::sha256;
use anyhow::{Context, Result, bail};

use crate::{
    notices,
    toolchain::{HOST, copy_tree, player_commit, remove_folder, run_tool},
    workspace_root,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Builds the release download from target/bundle/<host>/. `--dirty` allows a bundle built
/// from uncommitted changes, for trying the packaging out; such a download is never published.
///
/// # Errors
/// No bundle, a bundle from another version or commit, failing notices, or a failing step.
pub(crate) fn run(flag: Option<&str>) -> Result<ExitCode> {
    let allow_dirty = match flag {
        None => false,
        Some("--dirty") => true,
        Some(other) => bail!("usage: cargo xtask release [--dirty] (not `{other}`)"),
    };
    let root = workspace_root()?;
    let bundle = root.join("target").join("bundle").join(HOST.name);
    check_bundle(&bundle, &player_commit(&root)?, allow_dirty)?;

    let releases = root.join("target").join("dist");
    let name = format!("anygenesis-{VERSION}-{}", HOST.name);
    let stage = releases.join(&name);
    remove_folder(&stage)?;
    copy_tree(&bundle, &stage)?;
    let notices = notices::text(&root, &stage)?;
    fs::write(stage.join("THIRD-PARTY-NOTICES.txt"), notices)
        .context("writing THIRD-PARTY-NOTICES.txt")?;
    for licence in ["LICENSE-MIT", "LICENSE-APACHE"] {
        copy_tree(&root.join(licence), &stage.join(licence))?;
    }

    let download = package(&root, &releases, &stage)?;
    let bytes = fs::read(&download).with_context(|| format!("reading {}", download.display()))?;
    let digest = sha256::hex_digest(&bytes);
    record_digest(&releases.join("SHA256SUMS"), &download, &digest)?;
    println!(
        "{} written: {:.1} MB, SHA-256 {digest}",
        download.display(),
        bytes.len() as f64 / 1_000_000.0
    );
    Ok(ExitCode::SUCCESS)
}

/// Checks that the bundle was built for this version from the checked-out, clean commit.
fn check_bundle(bundle: &Path, commit: &str, allow_dirty: bool) -> Result<()> {
    let manifest_path = bundle.join("toolchain").join("toolchain.txt");
    let manifest = fs::read_to_string(&manifest_path).with_context(|| {
        format!(
            "reading {} (run `cargo xtask toolchain` first)",
            manifest_path.display()
        )
    })?;
    let field = |key: &str| {
        manifest
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
            .unwrap_or_default()
    };
    if field("anygenesis") != VERSION {
        bail!("the bundle is not version {VERSION}: rebuild it with `cargo xtask toolchain`");
    }
    if allow_dirty {
        return Ok(());
    }
    if commit.ends_with("-dirty") {
        bail!("the working tree has changes: commit them, rebuild the bundle, then release");
    }
    if field("player") != commit {
        bail!(
            "the bundle was built from {}, not the checked-out {commit}: rebuild it",
            field("player")
        );
    }
    Ok(())
}

/// Compiles the installer from `stage` with Inno Setup 7's ISCC (`ANYGENESIS_ISCC`, else its
/// per-user or per-machine install) and returns its path.
#[cfg(windows)]
fn package(root: &Path, releases: &Path, stage: &Path) -> Result<PathBuf> {
    let iscc = match env::var_os("ANYGENESIS_ISCC") {
        Some(path) => PathBuf::from(path),
        None => [
            env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("Programs")),
            env::var_os("ProgramFiles(x86)").map(PathBuf::from),
            env::var_os("ProgramFiles").map(PathBuf::from),
        ]
        .into_iter()
        .flatten()
        .map(|programs| programs.join("Inno Setup 7").join("ISCC.exe"))
        .find(|path| path.is_file())
        .context("Inno Setup 7 is not installed (or set ANYGENESIS_ISCC to its ISCC.exe)")?,
    };
    // Inno's name for the architecture this bundle's programs are built for.
    let architecture = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64compatible"
    };
    let installer = releases.join(format!("AnyGenesis-{VERSION}-{}-setup.exe", HOST.name));
    let mut command = Command::new(iscc);
    command
        .arg("/Q")
        .arg(format!("/DAppVersion={VERSION}"))
        .arg(format!("/DHostName={}", HOST.name))
        .arg(format!("/DArchitecture={architecture}"))
        .arg(format!("/DSourceDir={}", stage.display()))
        .arg(format!("/DOutputDir={}", releases.display()))
        .arg(
            root.join("packaging")
                .join("windows")
                .join("anygenesis.iss"),
        );
    run_tool(&mut command, "compiling the installer")?;
    Ok(installer)
}

/// Builds AnyGenesis.app from `stage`, signs it ad hoc and puts it in a disk image styled by
/// dmgbuild (`ANYGENESIS_DMGBUILD`, else on PATH; it needs no login session), returning the
/// image's path. The Developer ID signature and the notarisation a published image needs are
/// added in CI (.github/scripts/sign-macos.sh), so no build tool ever runs beside the key.
///
/// The programs go in Contents/MacOS and everything else, the toolchain included, in
/// Contents/Resources: codesign refuses folders of data inside Contents/MacOS.
#[cfg(target_os = "macos")]
fn package(root: &Path, releases: &Path, stage: &Path) -> Result<PathBuf> {
    let packaging = root.join("packaging").join("macos");
    let assets = root.join("crates").join("gui").join("assets");
    let work = releases.join("dmg-work");
    remove_folder(&work)?;
    fs::create_dir_all(&work).with_context(|| format!("creating {}", work.display()))?;

    let art = |arguments: &[&Path]| -> Result<()> {
        let mut command = Command::new("swift");
        command.arg(packaging.join("assets.swift")).args(arguments);
        run_tool(&mut command, "rendering the macOS art")
    };
    let iconset = work.join("AnyGenesis.iconset");
    art(&[Path::new("iconset"), &assets.join("icon.png"), &iconset])?;
    let icns = work.join("AnyGenesis.icns");
    let mut command = Command::new("iconutil");
    command
        .args(["-c", "icns"])
        .arg(&iconset)
        .arg("-o")
        .arg(&icns);
    run_tool(&mut command, "making the app icon")?;
    let backgrounds = work.join("background");
    art(&[Path::new("background"), &assets.join("fonts"), &backgrounds])?;
    let background = work.join("background.tiff");
    let mut command = Command::new("tiffutil");
    command
        .arg("-cathidpicheck")
        .arg(backgrounds.join("background.png"))
        .arg(backgrounds.join("background@2x.png"))
        .arg("-out")
        .arg(&background);
    run_tool(&mut command, "joining the background's two sizes")?;

    let app = work.join("AnyGenesis.app");
    let contents = app.join("Contents");
    for program in ["anygenesis-gui", "anygenesis"] {
        copy_tree(&stage.join(program), &contents.join("MacOS").join(program))?;
    }
    let resources = contents.join("Resources");
    for entry in [
        "toolchain",
        "THIRD-PARTY-NOTICES.txt",
        "LICENSE-MIT",
        "LICENSE-APACHE",
    ] {
        copy_tree(&stage.join(entry), &resources.join(entry))?;
    }
    copy_tree(&icns, &resources.join("AnyGenesis.icns"))?;
    let plist = fs::read_to_string(packaging.join("Info.plist"))
        .context("reading packaging/macos/Info.plist")?
        .replace("@VERSION@", VERSION);
    fs::write(contents.join("Info.plist"), plist).context("writing Info.plist")?;

    let mut command = Command::new("codesign");
    command.args(["--force", "--deep", "--sign", "-"]).arg(&app);
    run_tool(&mut command, "signing AnyGenesis.app ad hoc")?;
    let mut command = Command::new("codesign");
    command.args(["--verify", "--deep", "--strict"]).arg(&app);
    run_tool(&mut command, "verifying the signature of AnyGenesis.app")?;

    let image = releases.join(format!("AnyGenesis-{VERSION}-macos-arm64.dmg"));
    let define = |name: &str, path: &Path| format!("{name}={}", path.display());
    let tool = env::var_os("ANYGENESIS_DMGBUILD").unwrap_or_else(|| "dmgbuild".into());
    let mut command = Command::new(tool);
    command
        .arg("-s")
        .arg(packaging.join("dmg.py"))
        .args(["-D", &define("app", &app)])
        .args(["-D", &define("background", &background)])
        .arg("AnyGenesis")
        .arg(&image);
    run_tool(&mut command, "building the disk image")?;
    let mut command = Command::new("hdiutil");
    command.arg("verify").arg("-quiet").arg(&image);
    run_tool(&mut command, "verifying the disk image")?;
    Ok(image)
}

/// Lays out an AppDir from `stage` and turns it into an AppImage with appimagetool
/// (`ANYGENESIS_APPIMAGETOOL`, else on PATH), returning its path.
#[cfg(all(unix, not(target_os = "macos")))]
fn package(root: &Path, releases: &Path, stage: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let app_dir = releases.join("AnyGenesis.AppDir");
    remove_folder(&app_dir)?;
    copy_tree(stage, &app_dir)?;
    let linux = root.join("packaging").join("linux");
    copy_tree(&linux.join("AppRun"), &app_dir.join("AppRun"))?;
    copy_tree(
        &linux.join("anygenesis.desktop"),
        &app_dir.join("anygenesis.desktop"),
    )?;
    copy_tree(
        &root
            .join("crates")
            .join("gui")
            .join("assets")
            .join("icon.png"),
        &app_dir.join("anygenesis.png"),
    )?;
    let app_run = app_dir.join("AppRun");
    fs::set_permissions(&app_run, fs::Permissions::from_mode(0o755))
        .with_context(|| format!("making {} executable", app_run.display()))?;

    let image = releases.join(format!("AnyGenesis-{VERSION}-x86_64.AppImage"));
    let tool = env::var_os("ANYGENESIS_APPIMAGETOOL").unwrap_or_else(|| "appimagetool".into());
    let mut command = Command::new(tool);
    command
        .env("ARCH", "x86_64")
        // appimagetool is itself an AppImage; this runs it without FUSE (WSL has none).
        .env("APPIMAGE_EXTRACT_AND_RUN", "1");
    // A pinned copy of the part that starts the image; else appimagetool downloads the newest.
    if let Some(runtime) = env::var_os("ANYGENESIS_APPIMAGE_RUNTIME") {
        command.arg("--runtime-file").arg(runtime);
    }
    command.arg(&app_dir).arg(&image);
    run_tool(&mut command, "building the AppImage")?;
    Ok(image)
}

/// Writes `digest` for `download` into SHA256SUMS (`<digest>  <file name>` lines), keeping the
/// other downloads' lines.
fn record_digest(sums: &Path, download: &Path, digest: &str) -> Result<()> {
    let file_name = download
        .file_name()
        .context("the download has no file name")?
        .to_string_lossy()
        .into_owned();
    let old = fs::read_to_string(sums).unwrap_or_default();
    let mut lines: Vec<String> = old
        .lines()
        .filter(|line| line.split_once("  ").map(|(_, name)| name) != Some(&file_name))
        .map(str::to_owned)
        .collect();
    lines.push(format!("{digest}  {file_name}"));
    lines.sort_by_key(|line| line.split_once("  ").map(|(_, name)| name.to_owned()));
    fs::write(sums, lines.join("\n") + "\n").with_context(|| format!("writing {}", sums.display()))
}
