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

/// The volume name of the disk image, which is also where Finder mounts it.
#[cfg(target_os = "macos")]
const VOLUME: &str = "AnyGenesis";

/// The disk image window's content size in points, the size of the background art.
#[cfg(target_os = "macos")]
const DMG_WINDOW: (u32, u32) = (660, 400);

/// Finder's title bar, which the window's bounds include and the background does not.
#[cfg(target_os = "macos")]
const DMG_TITLE_BAR: u32 = 22;

/// Builds AnyGenesis.app from `stage`, signs it ad hoc (there is no Developer ID yet, so it is
/// neither notarised nor accepted by Gatekeeper without the user's first-launch approval) and
/// puts it in a styled disk image, returning the image's path.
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
    let disk = work.join("disk");
    let hidden = disk.join(".background");
    fs::create_dir_all(&hidden).with_context(|| format!("creating {}", hidden.display()))?;
    let mut command = Command::new("tiffutil");
    command
        .arg("-cathidpicheck")
        .arg(backgrounds.join("background.png"))
        .arg(backgrounds.join("background@2x.png"))
        .arg("-out")
        .arg(hidden.join("background.tiff"));
    run_tool(&mut command, "joining the background's two sizes")?;

    let app = disk.join("AnyGenesis.app");
    let contents = app.join("Contents");
    let mut bytes = 0;
    for program in ["anygenesis-gui", "anygenesis"] {
        bytes += copy_tree(&stage.join(program), &contents.join("MacOS").join(program))?;
    }
    let resources = contents.join("Resources");
    for entry in [
        "toolchain",
        "THIRD-PARTY-NOTICES.txt",
        "LICENSE-MIT",
        "LICENSE-APACHE",
    ] {
        bytes += copy_tree(&stage.join(entry), &resources.join(entry))?;
    }
    bytes += copy_tree(&icns, &resources.join("AnyGenesis.icns"))?;
    let plist = fs::read_to_string(packaging.join("Info.plist"))
        .context("reading packaging/macos/Info.plist")?
        .replace("@VERSION@", VERSION);
    fs::write(contents.join("Info.plist"), plist).context("writing Info.plist")?;
    std::os::unix::fs::symlink("/Applications", disk.join("Applications"))
        .context("linking Applications")?;

    let mut command = Command::new("codesign");
    command.args(["--force", "--deep", "--sign", "-"]).arg(&app);
    run_tool(&mut command, "signing AnyGenesis.app ad hoc")?;
    let mut command = Command::new("codesign");
    command.args(["--verify", "--deep", "--strict"]).arg(&app);
    run_tool(&mut command, "verifying the signature of AnyGenesis.app")?;

    let writable = work.join("writable.dmg");
    let mut command = Command::new("hdiutil");
    command
        .args([
            "create", "-quiet", "-ov", "-fs", "HFS+", "-format", "UDRW", "-volname", VOLUME,
        ])
        .arg("-size")
        .arg(format!("{}m", bytes / 1_000_000 * 12 / 10 + 32))
        .arg("-srcfolder")
        .arg(&disk)
        .arg(&writable);
    run_tool(&mut command, "creating the disk image")?;

    let mount = Path::new("/Volumes").join(VOLUME);
    if mount.exists() {
        bail!(
            "{} is already mounted: eject it and run again",
            mount.display()
        );
    }
    let mut command = Command::new("hdiutil");
    command
        .args(["attach", "-quiet", "-readwrite", "-noverify", "-noautoopen"])
        .arg(&writable);
    run_tool(&mut command, "mounting the disk image")?;
    let styled = style_window(&work);
    let detached = detach(&mount);
    styled?;
    detached?;

    let image = releases.join(format!("AnyGenesis-{VERSION}-macos-arm64.dmg"));
    if image.exists() {
        fs::remove_file(&image).with_context(|| format!("removing {}", image.display()))?;
    }
    let mut command = Command::new("hdiutil");
    command
        .args([
            "convert",
            "-quiet",
            "-format",
            "UDZO",
            "-imagekey",
            "zlib-level=9",
            "-o",
        ])
        .arg(&image)
        .arg(&writable);
    run_tool(&mut command, "compressing the disk image")?;
    let mut command = Command::new("hdiutil");
    command.arg("verify").arg("-quiet").arg(&image);
    run_tool(&mut command, "verifying the disk image")?;
    Ok(image)
}

/// Has Finder lay out the mounted volume's window: no toolbar, the background art, big icons
/// where the art leaves room for them. Finder keeps this in the volume's .DS_Store, so it
/// needs a login session to drive (the first run asks to let this program control Finder).
#[cfg(target_os = "macos")]
fn style_window(work: &Path) -> Result<()> {
    let (width, height) = DMG_WINDOW;
    let script = format!(
        r#"tell application "Finder"
    tell disk "{VOLUME}"
        open
        set current view of container window to icon view
        set toolbar visible of container window to false
        set statusbar visible of container window to false
        set sidebar width of container window to 0
        delay 2
        set the bounds of container window to {{200, 120, {right}, {bottom}}}
        set options to the icon view options of container window
        set arrangement of options to not arranged
        set icon size of options to 128
        set text size of options to 13
        set background picture of options to file ".background:background.tiff"
        delay 2
        close
        open
        delay 2
        set position of item "AnyGenesis.app" of container window to {{180, 200}}
        set position of item "Applications" of container window to {{480, 200}}
        delay 2
        close
        open
        update without registering applications
        delay 3
        close
    end tell
end tell
"#,
        right = 200 + width,
        bottom = 120 + height + DMG_TITLE_BAR,
    );
    let path = work.join("style.applescript");
    fs::write(&path, script).context("writing the Finder script")?;
    wait_for_finder_volume()?;
    let mut command = Command::new("osascript");
    command.arg(&path);
    run_tool(
        &mut command,
        "styling the disk image window with Finder (allow the control of Finder if asked)",
    )?;
    // Finder writes .DS_Store a moment after it closes the window.
    std::thread::sleep(std::time::Duration::from_secs(2));
    Ok(())
}

/// Waits until Finder lists the volume just mounted; it can lag a moment behind `hdiutil`.
#[cfg(target_os = "macos")]
fn wait_for_finder_volume() -> Result<()> {
    let question = format!(r#"tell application "Finder" to return exists disk "{VOLUME}""#);
    for _ in 0..15 {
        let output = Command::new("osascript")
            .args(["-e", &question])
            .output()
            .context("asking Finder about the disk image")?;
        if String::from_utf8_lossy(&output.stdout).trim() == "true" {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    bail!("Finder does not list the mounted {VOLUME} volume")
}

/// Ejects the mounted volume, retrying while Finder or Spotlight still hold it.
#[cfg(target_os = "macos")]
fn detach(mount: &Path) -> Result<()> {
    let mut last = None;
    for _ in 0..10 {
        let mut command = Command::new("hdiutil");
        command.args(["detach", "-quiet"]).arg(mount);
        match run_tool(&mut command, "ejecting the disk image") {
            Ok(()) => return Ok(()),
            Err(error) => last = Some(error),
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    Err(last.expect("at least one attempt was made"))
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
        .env("APPIMAGE_EXTRACT_AND_RUN", "1")
        .arg(&app_dir)
        .arg(&image);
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
