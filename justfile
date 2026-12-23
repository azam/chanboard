set ignore-comments
set shell := ["bash", "-eu", "-o", "pipefail", "-c"]

appimagetool_bin := if `echo $(command -v appimagetool)` != "" { `echo $(command -v appimagetool)` } else { justfile_dir() / ".bin" / "appimagetool" }
app_name := `cargo metadata --no-deps --format-version 1 | jq -r '.packages[0] | .name'`
app_version := `cargo metadata --no-deps --format-version 1 | jq -r '.packages[0] | .version'`
bin_name := `cargo metadata --no-deps --format-version 1 | jq -r '.packages[0].targets[0] | .name'`
git_revision := `git rev-parse HEAD`
# Where the AppImage looks for updates: the chanboard-latest release, which the release
# workflow moves to each new version. Needs zsyncmake to also write the .zsync file.
appimage_update_info := "gh-releases-zsync|azam|chanboard|chanboard-latest|" + app_name + "-x86_64.AppImage.zsync"

import? '.develop/devel.just'

default:
  @just --list

info:
  @echo "app_name: {{ app_name }}"
  @echo "app_version: {{ app_version }}"
  @echo "bin_name: {{ bin_name }}"
  @echo "git_revision: {{ git_revision }}"
  @echo "pwd: $(pwd)"
  @echo "path: ${PATH}"
  @echo "arch: {{ arch() }}"
  @echo "os: {{ os() }}"
  @echo "os_family: {{ os_family() }}"
  @echo "num_cpus: {{ num_cpus() }}"
  @echo "justfile_dir: {{ justfile_dir() }}"
  @echo "just: $(just --version) $(which just)"
  @echo "rustup: $(rustup --version) $(which rustup)"
  @echo "rustup toolchain list: $(rustup toolchain list)"
  @echo "cargo: $(cargo --version) $(which cargo)"
  @echo "cargo +nightly: $(cargo +nightly --version) $(which cargo)"
  @echo "rustc: $(rustc --version) $(which rustc)"
  @echo "sqlite3: $(sqlite3 --version)"
  @echo "appimagetool: $({{ appimagetool_bin }} --version) {{ appimagetool_bin }}"
  @echo "jq: $(jq --version) $(which jq)"

install-appimagetool:
  mkdir -p {{ justfile_dir() }}/.bin
  wget -O {{ justfile_dir() }}/.bin/appimagetool https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x {{ justfile_dir() }}/.bin/appimagetool

ensure-appimagetool:
  @if [[ ! -x "{{ appimagetool_bin }}" ]]; then echo "appimagetool not installed; run: just install-appimagetool"; exit 1; fi

ensure-tools:
  @if [[ -z "$(command -v just)" ]]; then echo "just not installed"; exit 1; fi
  @if [[ -z "$(command -v cargo)" ]]; then echo "cargo not installed"; exit 1; fi
  @if [[ -z "$(command -v jq)" ]]; then echo "jq not installed"; exit 1; fi
  @if [[ -z "$(command -v sqlite3)" ]]; then echo "sqlite3 not installed"; exit 1; fi

clean:
  cargo clean

fmt:
  cargo +nightly fmt

update:
  cargo +stable update

outdated:
  cargo outdated -R

doc +ARGS="":
  cargo +stable doc --workspace --no-deps  --locked {{ ARGS }}

test +ARGS="":
  cargo +stable nextest run --locked {{ ARGS }}
  cargo +stable test --doc --locked {{ ARGS }}

[doc('Package kanichan and check that it builds, without uploading')]
publish-kanichan-dry-run +ARGS="":
  cargo +stable publish --locked -p kanichan --dry-run {{ ARGS }}

[doc('Publish kanichan to crates.io; needs CARGO_REGISTRY_TOKEN')]
publish-kanichan +ARGS="":
  cargo +stable publish --locked -p kanichan {{ ARGS }}

build TARGET="--bin chanboard" +ARGS="":
  cargo +stable build --locked {{ TARGET }} {{ ARGS }}

build-release TARGET="--bin chanboard" +ARGS="":
  cargo +stable build --locked --release {{ TARGET }} {{ ARGS }}

[env("RUST_BACKTRACE", "full")]
run TARGET="--bin chanboard" +ARGS="":
  cargo +stable run --locked {{ TARGET }} {{ ARGS }}

ensure-release target_dir=(justfile_dir() / "target" / "release"):
  @if [[ ! -f {{ target_dir}}/{{ bin_name }} ]]; then just build-release; fi
  @if [[ ! -f {{ target_dir}}/{{ app_name }}.desktop ]]; then just build-release; fi
  @if [[ ! -f {{ target_dir}}/{{ bin_name }}.png ]]; then just build-release; fi

ensure-debug target_dir=(justfile_dir() / "target" / "debug"):
  @if [[ ! -f {{ target_dir}}/{{ bin_name }} ]]; then just build; fi
  @if [[ ! -f {{ target_dir}}/{{ app_name }}.desktop ]]; then just build; fi
  @if [[ ! -f {{ target_dir}}/{{ bin_name }}.png ]]; then just build; fi

# Packs the binary, desktop file and icon from target_dir into an AppDir and builds the AppImage.
# update_args is empty for debug builds, which do not check for updates.
[private]
appimage-pack target_dir output update_args="" : (ensure-appimagetool)
  rm -rf {{ target_dir }}/{{ app_name }}.AppDir
  mkdir -p {{ target_dir }}/{{ app_name }}.AppDir/usr/bin
  cp {{ target_dir }}/{{ bin_name }} {{ target_dir }}/{{ app_name }}.AppDir/usr/bin/
  cp {{ target_dir }}/{{ app_name }}.desktop {{ target_dir }}/{{ app_name }}.AppDir/{{ app_name }}.desktop
  cp {{ target_dir }}/{{ bin_name }}.png {{ target_dir }}/{{ app_name }}.AppDir/{{ bin_name }}.png
  ln -s usr/bin/{{ bin_name }} {{ target_dir }}/{{ app_name }}.AppDir/AppRun
  rm -f {{ output }} {{ output }}.zsync
  ARCH=x86_64 {{ appimagetool_bin }} {{ update_args }} {{ target_dir }}/{{ app_name }}.AppDir {{ output }}

[doc('Build the release AppImage, which updates from GitHub releases')]
appimage: (ensure-release) (appimage-pack (justfile_dir() / "target" / "release") (app_name + "-x86_64.AppImage") ("-u \"" + appimage_update_info + "\""))

[doc('Build the debug AppImage, chanboard-debug-x86_64.AppImage')]
appimage-debug: (ensure-debug) (appimage-pack (justfile_dir() / "target" / "debug") (app_name + "-debug-x86_64.AppImage"))

[doc('Build the Debian package, chanboard-x86_64.deb')]
deb: (ensure-release)
  #!/usr/bin/env bash
  set -euo pipefail
  if [[ "$(uname -s)" != Linux ]]; then echo "Debian packages are built on Linux"; exit 1; fi
  if [[ -z "$(command -v dpkg-deb)" && -z "$(command -v ar)" ]]; then echo "dpkg-deb or ar is required"; exit 1; fi
  case "$(uname -m)" in
    x86_64) deb_arch=amd64; file_arch=x86_64 ;;
    aarch64) deb_arch=arm64; file_arch=aarch64 ;;
    *) echo "unsupported architecture: $(uname -m)"; exit 1 ;;
  esac
  target_dir="{{ justfile_dir() }}/target/release"
  pkg_root="{{ justfile_dir() }}/target/deb/{{ app_name }}"
  output="{{ justfile_dir() }}/{{ app_name }}-${file_arch}.deb"
  rm -rf "$pkg_root"
  mkdir -p "$pkg_root/DEBIAN" \
    "$pkg_root/usr/bin" \
    "$pkg_root/usr/share/applications" \
    "$pkg_root/usr/share/icons/hicolor/512x512/apps" \
    "$pkg_root/usr/share/doc/{{ app_name }}"
  install -m 755 "$target_dir/{{ bin_name }}" "$pkg_root/usr/bin/{{ bin_name }}"
  install -m 644 "$target_dir/{{ app_name }}.desktop" "$pkg_root/usr/share/applications/{{ app_name }}.desktop"
  install -m 644 "$target_dir/{{ bin_name }}.png" "$pkg_root/usr/share/icons/hicolor/512x512/apps/{{ bin_name }}.png"
  install -m 644 "{{ justfile_dir() }}/LICENSE" "$pkg_root/usr/share/doc/{{ app_name }}/copyright"
  installed_size="$(du -sk "$pkg_root/usr" | cut -f1)"
  # Runtime libraries the binary links or loads: xkbcommon, Wayland, EGL, and the Vulkan loader.
  {
    echo "Package: {{ app_name }}"
    echo "Version: {{ app_version }}"
    echo "Section: net"
    echo "Priority: optional"
    echo "Architecture: ${deb_arch}"
    echo "Maintainer: azam <azamshul@gmail.com>"
    echo "Installed-Size: ${installed_size}"
    echo "Depends: libc6, libgcc-s1, libxkbcommon0, libwayland-client0, libwayland-egl1, libegl1, libvulkan1"
    echo "Recommends: mesa-vulkan-drivers, fonts-noto-cjk"
    echo "Homepage: https://github.com/azam/chanboard"
    echo "Description: Viewer for 5ch variant boards"
    echo " ChanBoard shows the board list, the threads of a board, and the posts of a thread."
  } > "$pkg_root/DEBIAN/control"
  rm -f "$output"
  if [[ -n "$(command -v dpkg-deb)" ]]; then
    dpkg-deb --root-owner-group --build "$pkg_root" "$output"
  else
    # A .deb is an ar archive. This path is for hosts without dpkg-deb.
    deb_tmp="$(mktemp -d)"
    trap 'rm -rf "$deb_tmp"' EXIT
    printf '2.0\n' > "$deb_tmp/debian-binary"
    tar -C "$pkg_root/DEBIAN" --owner=0 --group=0 -czf "$deb_tmp/control.tar.gz" .
    tar -C "$pkg_root" --owner=0 --group=0 --exclude=./DEBIAN -czf "$deb_tmp/data.tar.gz" .
    (cd "$deb_tmp" && ar rcs "$output" debian-binary control.tar.gz data.tar.gz)
  fi
  echo "wrote $output"

[doc('Build the Windows release and zip chanboard.exe')]
release-windows target_dir=(justfile_dir() / "target" / "release"): (build-release)
  #!/usr/bin/env bash
  set -euo pipefail
  host="$(rustc +stable -vV | sed -n 's/^host: //p')"
  archive="{{ app_name }}-${host}.zip"
  rm -f "$archive"
  (cd "{{ target_dir }}" && zip "{{ justfile_dir() }}/$archive" "{{ bin_name }}.exe")
  echo "wrote $archive"

[private]
app-bundle-macos target_dir bundle:
  #!/usr/bin/env bash
  set -euo pipefail
  if [[ "$(uname -s)" != Darwin ]]; then echo "macOS app bundles are built on macOS"; exit 1; fi
  contents="{{ justfile_dir() }}/{{ bundle }}/Contents"
  rm -rf "{{ justfile_dir() }}/{{ bundle }}"
  mkdir -p "$contents/MacOS" "$contents/Resources"
  cp "{{ target_dir }}/{{ bin_name }}" "$contents/MacOS/{{ bin_name }}"
  cp "{{ target_dir }}/{{ bin_name }}.icns" "$contents/Resources/{{ bin_name }}.icns"
  cp "{{ target_dir }}/Info.plist" "$contents/Info.plist"
  printf 'APPL????' > "$contents/PkgInfo"
  echo "wrote {{ bundle }}"

[doc('Build the release macOS app, chanboard.app')]
release-macos: (build-release) (app-bundle-macos (justfile_dir() / "target" / "release") (app_name + ".app"))

[doc('Build the debug macOS app, chanboard-debug.app')]
debug-macos: (build) (app-bundle-macos (justfile_dir() / "target" / "debug") (app_name + "-debug.app"))

[doc('Add test board sets, categories and boards to the boards database')]
seed-test-data data_dir=(justfile_dir() / "target" / app_name / "data"):
  #!/usr/bin/env bash
  set -euo pipefail
  mkdir -p "{{ data_dir }}"
  db="{{ data_dir }}/boards.db"
  sqlite3 "$db" < "{{ justfile_dir() }}/crates/kanichan/src/store/schema/schema_0001.sql"
  sqlite3 "$db" <<'SQL'
  -- Test data: one board set, 3 categories, 2 boards in each.
  -- Ids come from the tables, so the script can run on a database that already has rows.
  -- Running it again adds nothing.

  INSERT INTO board_sets (position, board_type, title, server)
  SELECT COALESCE((SELECT MAX(position) + 1 FROM board_sets), 0), 'giko', '【テスト】5ch.io', NULL
  WHERE NOT EXISTS (SELECT 1 FROM board_sets WHERE title = '【テスト】5ch.io');

  INSERT INTO categories (board_set_id, position, title)
  SELECT board_sets.id, seed.column1, seed.column2
  FROM board_sets
  JOIN (VALUES (0, 'ニュース'), (1, '実況・配信'), (2, '趣味')) AS seed
  WHERE board_sets.title = '【テスト】5ch.io'
    AND NOT EXISTS (
      SELECT 1 FROM categories
      WHERE categories.board_set_id = board_sets.id AND categories.position = seed.column1
    );

  INSERT INTO boards (board_set_id, key, title, server)
  SELECT board_sets.id, seed.column1, seed.column2, seed.column3
  FROM board_sets
  JOIN (VALUES
      ('news4vip', 'ニュー速VIP', 'mi.5ch.io'),
      ('news', 'ニュース速報', 'hayabusa9.5ch.io'),
      ('livejupiter', 'なんでも実況J', 'eagle.5ch.io'),
      ('livegalileo', 'なんでも実況G', 'nova.5ch.io'),
      ('morningcoffee', 'モ娘（狼）', 'kizuna.5ch.io'),
      ('momoclo', 'ももクロ', 'fate.5ch.io')
    ) AS seed
  WHERE board_sets.title = '【テスト】5ch.io'
    AND NOT EXISTS (
      SELECT 1 FROM boards
      WHERE boards.board_set_id = board_sets.id AND boards.key = seed.column1
    );

  INSERT INTO category_boards (category_id, board_id, position)
  SELECT categories.id, boards.id, seed.column3
  FROM board_sets
  JOIN (VALUES
      ('ニュース', 'news4vip', 0),
      ('ニュース', 'news', 1),
      ('実況・配信', 'livejupiter', 0),
      ('実況・配信', 'livegalileo', 1),
      ('趣味', 'morningcoffee', 0),
      ('趣味', 'momoclo', 1)
    ) AS seed
  JOIN categories ON categories.board_set_id = board_sets.id AND categories.title = seed.column1
  JOIN boards ON boards.board_set_id = board_sets.id AND boards.key = seed.column2
  WHERE board_sets.title = '【テスト】5ch.io'
    AND NOT EXISTS (
      SELECT 1 FROM category_boards
      WHERE category_boards.category_id = categories.id AND category_boards.board_id = boards.id
    );

  UPDATE boards
  SET attrs = CAST('{"is_starred":true}' AS BLOB)
  WHERE key IN ('news4vip', 'morningcoffee')
    AND attrs IS NULL
    AND board_set_id = (SELECT id FROM board_sets WHERE title = '【テスト】5ch.io');
  SQL
  echo "seeded $db"

[doc('Test kanichan with the lowest dependency versions its ranges allow')]
test-kanichan-min-versions:
  #!/usr/bin/env bash
  set -euo pipefail
  # Copy kanichan out of the workspace so chanboard's exact versions do not apply.
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  mkdir "$tmp/kanichan"
  cp -R crates/kanichan/Cargo.toml crates/kanichan/src "$tmp/kanichan/"
  # Outside the workspace, so the inherited package fields and lints are written out.
  manifest="$tmp/kanichan/Cargo.toml"
  sed -i.bak \
    -e 's/^edition\.workspace = true$/edition = "2024"/' \
    -e 's/^authors\.workspace = true$/authors = []/' \
    -e 's/^license\.workspace = true$/license = "MIT"/' \
    -e 's/^repository\.workspace = true$/repository = ""/' \
    -e '/^\[lints\]$/,/^workspace = true$/d' \
    "$manifest"
  rm -f "$manifest.bak"
  printf '\n[workspace]\n' >> "$manifest"
  cd "$tmp/kanichan"
  # Lowest release each range allows that resolves and compiles. Transitive crates keep the versions cargo picks.
  cargo +stable generate-lockfile
  # The start of each range in Cargo.toml, read through cargo metadata: ^1.0.50 gives 1.0.50, ^0.8 gives 0.8.0.
  pins="$(cargo +stable metadata --format-version 1 --no-deps | jq -r '
    .packages[] | select(.name == "kanichan") | .dependencies[]
    | (.req | ltrimstr("^") | ltrimstr("=") | ltrimstr("~") | split(".")) as $v
    | "\(.name) \($v[0]).\($v[1] // "0").\($v[2] // "0")"')"
  while read -r crate version; do
    # A crate in the graph at two major versions needs the major version in its spec.
    if [[ "$(grep -c "^name = \"$crate\"$" Cargo.lock)" -gt 1 ]]; then
      spec="$crate@${version%%.*}"
    else
      spec="$crate"
    fi
    cargo +stable update -p "$spec" --precise "$version"
    # serde must match its derive and core crates.
    if [[ "$crate" == serde ]]; then
      cargo +stable update -p serde_derive --precise "$version"
      cargo +stable update -p serde_core --precise "$version"
    fi
  done <<< "$pins"
  cargo +stable test --locked --all-features
  cargo +stable test --locked --doc
