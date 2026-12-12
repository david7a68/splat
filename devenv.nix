{
  pkgs,
  lib,
  ...
}: let
  patchedCrate = crate: version: sha256: patch:
    pkgs.stdenvNoCC.mkDerivation {
      name = "${crate}-${version}";
      src = pkgs.fetchurl {
        url = "https://static.crates.io/crates/${crate}/${crate}-${version}.crate";
        inherit sha256;
      };
      unpackPhase = "tar xzf $src --strip-components=1";
      patches = [patch];
      installPhase = "mkdir -p $out && cp -r . $out/";
    };
  gpui = patchedCrate "gpui-pre" "0.3.14" "ab22c23c1304a0b3f34f64568f59a4ce2abbfab3727273a90c66b37924d31089" ./nix/gpui.patch;
  gpuiBase = patchedCrate "gpui-base" "0.11.0" "604d277dd339c63d13a3016d22a84622cc7511fdfd8e88573c0709088ede3500" ./nix/gpui-base.patch;
  # GUI test captures (`gui::harness`) use an Intel or AMD GPU when there is one, otherwise
  # Mesa's software Vulkan driver.
  lavapipe = "${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.${pkgs.stdenv.hostPlatform.parsed.cpu.name}.json";
  withSoftwareVulkan = command: ''
    case ":$VK_DRIVER_FILES:" in
      *":${lavapipe}:"*) ;;
      *) export VK_DRIVER_FILES="''${VK_DRIVER_FILES:+$VK_DRIVER_FILES:}${lavapipe}" ;;
    esac
    ${command}
  '';
in {
  imports = [./nix/rust-toolchain.nix];
  # GPUI builds against fontconfig, FreeType, xkbcommon, Wayland and xcb through pkg-config.
  packages = with pkgs; [git pkg-config alejandra dbus] ++ lib.optionals stdenv.isLinux [util-linux fontconfig freetype libxkbcommon wayland libxcb vulkan-loader];
  languages.c.enable = false;

  env.LD_LIBRARY_PATH = lib.makeLibraryPath (with pkgs; [
    libGL
    vulkan-loader
    libxkbcommon
    wayland
    libx11
    libxcursor
    libxi
    libxrandr
    libxcb
    fontconfig
    freetype
  ]);

  env.__EGL_VENDOR_LIBRARY_FILENAMES = "${pkgs.mesa}/share/glvnd/egl_vendor.d/50_mesa.json";
  # The app uses the GPU's own Mesa Vulkan driver: `enterShell` lists the driver for each Intel or
  # AMD GPU it finds. The Vulkan loader starts every listed driver, and the AMD and software
  # drivers bring LLVM, about 30 MB in each process that lists them, so a driver for a GPU that is
  # not there is not listed. NVIDIA's own driver is not listed: Nix's Vulkan loader does not find
  # its library. With no Intel or AMD GPU, the shell lists Mesa's software Vulkan driver (lavapipe)
  # in their place. The tests always list it (`withSoftwareVulkan`).
  enterShell = ''
    ln -sfn ${gpui} "$DEVENV_ROOT/.devenv/gpui-pre"
    ln -sfn ${gpuiBase} "$DEVENV_ROOT/.devenv/gpui-base"
    drivers=
    for vendor in $(cat /sys/class/drm/card*/device/vendor 2>/dev/null | sort -u); do
      case "$vendor" in
        0x8086) driver=intel ;;
        0x1002) driver=radeon ;;
        *) continue ;;
      esac
      drivers="''${drivers:+$drivers:}${pkgs.mesa}/share/vulkan/icd.d/''${driver}_icd.${pkgs.stdenv.hostPlatform.parsed.cpu.name}.json"
    done
    export VK_DRIVER_FILES="''${drivers:-${lavapipe}}"
  '';

  scripts.dev-run.exec = "cargo run --locked";
  # Test targets unify test-support features from dev dependencies. Lint the normal
  # build on its own so it also covers the live recording and credentials paths.
  scripts.check.exec = "cargo fmt --check && cargo clippy --locked --workspace --lib --bins -- -D warnings && cargo clippy --locked --all-targets -- -D warnings";
  # Run once in the seed worktree before copying target/ to implementers.
  scripts.audit-warm.exec = "cargo test --locked --no-run && check";
  # The GPUI page tests and their captures (`src/gui/`). Captures land in
  # artifacts/screenshots/gpui/. `gui-test [filter] [test args]`: the filter defaults to `gui::`,
  # for example `gui-test gui::pages::run -- --nocapture`.
  scripts.gui-test.exec = ''
    filter="''${1:-gui::}"
    if [ "$#" -gt 0 ]; then
      shift
    fi
    if [ "''${1:-}" = "--" ]; then
      shift
    fi
    ${withSoftwareVulkan ''cargo test --locked --package splat --lib -- "$filter" "$@"''}
    status=$?
    echo "Captures: $PWD/artifacts/screenshots/gpui"
    exit "$status"
  '';
  enterTest = withSoftwareVulkan "cargo test --locked";
}
