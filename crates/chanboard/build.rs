use std::error::Error;
use std::fs::{create_dir_all, read_dir, read_to_string, remove_dir_all};
use std::path::{Path, PathBuf};
use std::process::exit;

use cargo_toml::{Manifest, Value};
use tempfile::tempdir;

fn main() {
  // MSVC builds otherwise import vcruntime140.dll. This links that runtime into the exe
  // and leaves the Universal CRT, which ships with Windows, dynamically linked.
  static_vcruntime::metabuild();

  println!("cargo::rerun-if-changed=build.rs");
  println!("cargo::rerun-if-changed=assets/icons");
  println!("cargo::rerun-if-changed=assets/labels");

  if let Err(err) = generate_desktop_file() {
    println!("cargo::error=Failed generating desktop file: {err}");
    exit(-1);
  }

  if let Err(err) = generate_icon_file() {
    println!("cargo::error=Failed generating icon file: {err}");
    exit(-1);
  }

  if let Err(err) = generate_info_plist() {
    println!("cargo::error=Failed generating Info.plist: {err}");
    exit(-1);
  }

  let assets_dir_path = match generate_assets() {
    Ok(p) => p,
    Err(err) => {
      println!("cargo::error=Failed generating assets: {err}");
      exit(-1);
    }
  };
  let assets_dir = match assets_dir_path.as_os_str().to_str() {
    Some(s) => s,
    None => {
      println!("cargo::error=Failed generating assets directory path");
      exit(-1);
    }
  };
  println!("cargo::warning=APP_ASSETS_DIR={assets_dir}");
  println!("cargo::rustc-env=APP_ASSETS_DIR={assets_dir}");

  let namespace = match namespace() {
    Ok(s) => s,
    Err(err) => {
      println!("cargo::error=Failed getting namespace: {err}");
      exit(-1);
    }
  };
  println!("cargo::warning=APP_NAMESPACE={namespace}");
  println!("cargo::rustc-env=APP_NAMESPACE={namespace}");

  if let Err(err) = embed_windows_icon() {
    println!("cargo::error=Failed embedding the Windows icon: {err}");
    exit(-1);
  }
}

/// Puts the generated `.ico` into the Windows executable. Does nothing for other targets.
fn embed_windows_icon() -> Result<(), Box<dyn Error>> {
  println!("cargo::rerun-if-env-changed=CARGO_CFG_TARGET_OS");
  if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
    return Ok(());
  }
  let ico_file = target_dir()?.join(format!("{}.ico", bin_name()?));
  let mut resource = winresource::WindowsResource::new();
  resource.set_icon(&ico_file.to_string_lossy());
  resource.compile()?;
  Ok(())
}

/// Renders the app SVG into a square PNG of `size` pixels, keeping its aspect ratio.
fn render_icon_png(svg_tree: &resvg::usvg::Tree, size: u32) -> Result<Vec<u8>, Box<dyn Error>> {
  use resvg::tiny_skia::{Pixmap, Transform};

  let svg_size = svg_tree.size();
  let scale = size as f32 / svg_size.width().max(svg_size.height());
  let dx = (size as f32 - svg_size.width() * scale) / 2.0;
  let dy = (size as f32 - svg_size.height() * scale) / 2.0;
  let mut pixmap = Pixmap::new(size, size).ok_or("Failed creating pixmap")?;
  resvg::render(
    svg_tree,
    Transform::from_translate(dx, dy).pre_scale(scale, scale),
    &mut pixmap.as_mut(),
  );
  Ok(pixmap.encode_png()?)
}

/// Writes a Windows `.ico` holding PNG images of 16 to 256 pixels.
fn write_ico(svg_tree: &resvg::usvg::Tree, path: &Path) -> Result<(), Box<dyn Error>> {
  const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
  let images = SIZES
    .iter()
    .map(|&size| render_icon_png(svg_tree, size))
    .collect::<Result<Vec<_>, _>>()?;
  let mut ico = Vec::new();
  ico.extend(0u16.to_le_bytes()); // reserved
  ico.extend(1u16.to_le_bytes()); // type: icon
  ico.extend((SIZES.len() as u16).to_le_bytes());
  let mut offset = 6 + 16 * SIZES.len() as u32;
  for (&size, png) in SIZES.iter().zip(&images) {
    // 256 is stored as 0.
    ico.push(if size >= 256 { 0 } else { size as u8 });
    ico.push(if size >= 256 { 0 } else { size as u8 });
    ico.push(0); // palette colors
    ico.push(0); // reserved
    ico.extend(1u16.to_le_bytes()); // color planes
    ico.extend(32u16.to_le_bytes()); // bits per pixel
    ico.extend((png.len() as u32).to_le_bytes());
    ico.extend(offset.to_le_bytes());
    offset += png.len() as u32;
  }
  for png in &images {
    ico.extend(png);
  }
  std::fs::write(path, ico)?;
  Ok(())
}

/// Writes a macOS `.icns` holding PNG images for each icon type and its Retina variant.
fn write_icns(svg_tree: &resvg::usvg::Tree, path: &Path) -> Result<(), Box<dyn Error>> {
  // Icon type and pixel size, from Apple's icon image format.
  const TYPES: [(&[u8; 4], u32); 11] = [
    (b"icp4", 16),
    (b"icp5", 32),
    (b"icp6", 64),
    (b"ic07", 128),
    (b"ic08", 256),
    (b"ic09", 512),
    (b"ic10", 1024),
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic13", 256),
    (b"ic14", 512),
  ];
  let mut entries = Vec::new();
  for (icon_type, size) in TYPES {
    let png = render_icon_png(svg_tree, size)?;
    entries.extend(icon_type);
    entries.extend(((png.len() + 8) as u32).to_be_bytes());
    entries.extend(png);
  }
  let mut icns = Vec::with_capacity(entries.len() + 8);
  icns.extend(b"icns");
  icns.extend(((entries.len() + 8) as u32).to_be_bytes());
  icns.extend(entries);
  std::fs::write(path, icns)?;
  Ok(())
}

fn manifest() -> Result<Manifest, Box<dyn Error>> {
  Ok(Manifest::from_path(PathBuf::from(env!(
    "CARGO_MANIFEST_PATH"
  )))?)
}

fn namespace() -> Result<String, Box<dyn Error>> {
  manifest()?
    .package()
    .metadata
    .as_ref()
    .map(Value::as_table)
    .flatten()
    .map(|t| t.get(env!("CARGO_PKG_NAME")))
    .flatten()
    .map(Value::as_table)
    .flatten()
    .map(|t| t.get("namespace"))
    .flatten()
    .map(Value::as_str)
    .flatten()
    .map(String::from)
    .ok_or_else(|| {
      println!("cargo::error=namespace entry not found");
      exit(1);
    })
}

fn bin_name() -> Result<String, Box<dyn Error>> {
  manifest()?
    .bin
    .get(0)
    .map(|bin| bin.name.clone())
    .flatten()
    .ok_or_else(|| {
      println!("cargo::error=bin entry not found");
      exit(1);
    })
}

fn target_dir() -> Result<PathBuf, Box<dyn Error>> {
  let mut dir = PathBuf::from(std::env::var("OUT_DIR")?);
  while dir.file_name().is_some_and(|name| name != "build") {
    dir.pop();
  }
  dir.pop();
  Ok(dir)
}

fn out_dir() -> Result<PathBuf, Box<dyn Error>> {
  Ok(std::env::var("OUT_DIR").map(PathBuf::from)?)
}

fn manifest_dir() -> Result<PathBuf, Box<dyn Error>> {
  Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

fn generate_desktop_file() -> Result<PathBuf, Box<dyn Error>> {
  let app_name = env!("CARGO_PKG_NAME");
  let app_comment = env!("CARGO_PKG_DESCRIPTION");
  let target_dir = target_dir()?;
  let bin_name = bin_name()?;
  let desktop_file = target_dir.join(format!("{app_name}.desktop"));
  create_dir_all(&target_dir)?;
  let body = format!(
    "[Desktop Entry]
Type=Application
Exec={bin_name}
Icon={bin_name}
StartupWMClass={bin_name}
Terminal=false
Categories=Network;
Name={app_name}
Name[ja_JP]={app_name}
Name[en_US]={app_name}
Comment={app_comment}
Comment[ja_JP]={app_comment}
Comment[en_US]={app_comment}"
  );
  std::fs::write(&desktop_file, body)?;
  Ok(desktop_file)
}

fn generate_icon_file() -> Result<PathBuf, Box<dyn Error>> {
  use resvg::tiny_skia::{Pixmap, Transform};
  use resvg::usvg::{FontdbResolver, Options, Resolvers, Tree};

  let bin_name = bin_name()?;
  let target_dir = target_dir()?;
  let manifest_dir = manifest_dir()?;
  let svg_file = manifest_dir.join("assets").join("icons").join("app.svg");
  let png_file = target_dir.join(format!("{bin_name}.png"));
  let svg_opts = Options::default();
  let svg_data = std::fs::read(svg_file)?;
  let svg_font_resolver = FontdbResolver::system();
  let svg_resolvers = Resolvers {
    font: &svg_font_resolver,
    ..Resolvers::default()
  };
  let svg_tree = Tree::from_data(&svg_data, &svg_opts, &svg_resolvers)?;
  let pixmap_size = svg_tree.size().to_int_size();
  let mut pixmap = match Pixmap::new(pixmap_size.width(), pixmap_size.height()) {
    Some(pixmap) => pixmap,
    None => {
      println!("cargo::error=Failed creating pixmap");
      exit(-1);
    }
  };
  resvg::render(&svg_tree, Transform::default(), &mut pixmap.as_mut());
  pixmap.save_png(&png_file)?;
  write_ico(&svg_tree, &target_dir.join(format!("{bin_name}.ico")))?;
  write_icns(&svg_tree, &target_dir.join(format!("{bin_name}.icns")))?;
  Ok(png_file)
}

/// Writes the `Info.plist` of the macOS app bundle.
fn generate_info_plist() -> Result<PathBuf, Box<dyn Error>> {
  let app_name = env!("CARGO_PKG_NAME");
  let version = env!("CARGO_PKG_VERSION");
  let bin_name = bin_name()?;
  let bundle_id = namespace()?;
  let plist_file = target_dir()?.join("Info.plist");
  let body = format!(
    r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>{app_name}</string>
  <key>CFBundleDisplayName</key><string>{app_name}</string>
  <key>CFBundleIdentifier</key><string>{bundle_id}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleExecutable</key><string>{bin_name}</string>
  <key>CFBundleIconFile</key><string>{bin_name}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#
  );
  std::fs::write(&plist_file, body)?;
  Ok(plist_file)
}

fn copy_dir_all(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> Result<(), Box<dyn Error>> {
  std::fs::create_dir_all(&dst)?;
  for entry in read_dir(src)? {
    let entry = entry?;
    let file_type = entry.file_type()?;
    if file_type.is_dir() {
      copy_dir_all(entry.path(), dst.as_ref().join(entry.file_name()))?;
    } else {
      std::fs::copy(entry.path(), dst.as_ref().join(entry.file_name()))?;
    }
  }
  Ok(())
}

fn generate_assets() -> Result<PathBuf, Box<dyn Error>> {
  let assets_src_dir = manifest_dir()?.join("assets");
  let assets_out_dir = out_dir()?.join("assets");
  let assets_tmp_dir = tempdir()?;
  let assets_dst_dir = assets_tmp_dir.path();
  println!(
    "cargo::warning=Assets out directory: {}",
    assets_out_dir.display()
  );
  println!(
    "cargo::warning=Assets temp directory: {}",
    assets_dst_dir.display()
  );
  let src_glob_path = assets_src_dir.join("**").join("*");
  let src_glob_pattern = match src_glob_path.to_str() {
    Some(s) => s,
    None => {
      println!("cargo::error=Failed converting path");
      exit(1);
    }
  };
  let paths = glob::glob(src_glob_pattern)?;
  for entry in paths {
    let src = entry?;
    if !src.is_file() {
      continue;
    }
    let rel = src.strip_prefix(&assets_src_dir)?;
    let dst = assets_dst_dir.join(rel);
    if let Some(parent) = dst.parent() {
      if !parent.is_dir() {
        create_dir_all(parent)?;
      }
    }
    if let Some(ext) = &src.extension()
      && ext.eq_ignore_ascii_case("svg")
    {
      optimize_svg(src, dst)?;
    } else if let Some(ext) = &src.extension()
      && ext.eq_ignore_ascii_case("ftl")
    {
      optimize_ftl(&src, &dst)?;
    } else {
      std::fs::copy(&src, &dst)?;
    }
  }
  if assets_out_dir.exists() {
    remove_dir_all(&assets_out_dir)?;
  }
  copy_dir_all(&assets_dst_dir, &assets_out_dir)?;
  Ok(assets_out_dir)
}

fn optimize_svg(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> Result<(), Box<dyn Error>> {
  let src_svg = read_to_string(&src)?;
  let dst_svg = svgtidy::optimize(&src_svg);
  std::fs::write(&dst, dst_svg)?;
  Ok(())
}

fn optimize_ftl(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> Result<(), Box<dyn Error>> {
  let src_ftl = read_to_string(&src)?;
  let mut dst_ftl = String::new();
  for src_line in src_ftl.lines() {
    // In FTL, comments start at column 0 with '#', '##', or '###'
    let is_comment = src_line.starts_with('#');
    let is_empty = src_line.trim().is_empty();
    if is_comment || is_empty {
      continue;
    }
    dst_ftl.push_str(src_line.trim_end());
    dst_ftl.push('\n');
  }
  std::fs::write(&dst, dst_ftl)?;
  Ok(())
}
