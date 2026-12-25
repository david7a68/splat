{
  config,
  pkgs,
  lib,
  ...
}: let
  patchedSource = name: url: sha256: patch:
    pkgs.stdenvNoCC.mkDerivation {
      inherit name;
      src = pkgs.fetchurl {inherit url sha256;};
      unpackPhase = "tar xzf $src --strip-components=1";
      # Read the patch during evaluation so devenv notices edits to it.
      patches = [(builtins.toFile (baseNameOf patch) (builtins.readFile patch))];
      # Cargo builds the libraries. Kit's Makefile builds its web demo.
      dontBuild = true;
      installPhase = "mkdir -p $out && cp -r . $out/";
    };
  gpui =
    patchedSource "gpui-0.3.0"
    "https://static.crates.io/crates/gpui/gpui-0.3.0.crate"
    "92c8921628e3982138048a3f759d156040a440ca299c99977a8472e4c311035c"
    ./nix/gpui.patch;
  # The published Kit crates still use the preview runtime. Keep both crates on
  # one revision of the upstream migration to GPUI 0.3.0.
  kitRev = "8ee238fcef5ab071529a628fb5a506eb86111144";
  gpuiKit =
    patchedSource "gpui-kit-${kitRev}"
    "https://codeload.github.com/longbridge/gpui-kit/tar.gz/${kitRev}"
    "1kxkakshxzlanrqi1xxy5z3l3r64l3qhljhikwjvc6b2yv72zix4"
    ./nix/gpui-base.patch;
  lavapipe = "${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.${pkgs.stdenv.hostPlatform.parsed.cpu.name}.json";

  # gui-test, devenv test and direct Cargo tests all start here. Keep the app and
  # the interactive gallery on the shell's GPU. Set these before test threads start.
  cargo = pkgs.writeShellScriptBin "cargo" ''
    # Skip global options. Stop at the subcommand so an app argument named "test" has no effect.
    cargo_test() {
      while (( $# )); do
        case "$1" in
          test|t) return 0 ;;
          --color|--config|-C|-Z) shift ;;
          -*) ;;
          *) break ;;
        esac
        shift
      done
      return 1
    }
    # Format changed files only (scripts/fast_fmt.py). Other options and folders keep Cargo's own.
    if [ "''${1:-}" = fmt ] && [ "$PWD" -ef "''${DEVENV_ROOT:-/}" ] && [ -f scripts/fast_fmt.py ]; then
      plain=yes
      for option in "''${@:2}"; do
        case "$option" in --all|--check|--) ;; *) plain=no ;; esac
      done
      if [ "$plain" = yes ]; then
        exec ${pkgs.python3}/bin/python3 scripts/fast_fmt.py "''${@:2}"
      fi
    fi
    if cargo_test "$@"; then
      if [ "''${SPLAT_GUI_GPU:-}" != 1 ]; then
        # GPUI prefers a hardware OpenGL adapter even over software Vulkan.
        export VK_DRIVER_FILES="${lavapipe}" LP_NUM_THREADS=2
        export __EGL_VENDOR_LIBRARY_FILENAMES=/dev/null LIBGL_ALWAYS_SOFTWARE=1
        unset GPUI_DEVICE_ID GPUI_FONTS_GAMMA
        unset GPUI_FONTS_GRAYSCALE_ENHANCED_CONTRAST GPUI_FONTS_SUBPIXEL_ENHANCED_CONTRAST
      elif [[ ":$VK_DRIVER_FILES:" != *":${lavapipe}:"* ]]; then
        export VK_DRIVER_FILES="''${VK_DRIVER_FILES:+$VK_DRIVER_FILES:}${lavapipe}"
      fi
    fi
    exec ${config.languages.rust.toolchainPackage}/bin/cargo "$@"
  '';
in {
  imports = [./nix/rust-toolchain.nix];
  # GPUI builds against fontconfig, FreeType, xkbcommon, Wayland and xcb through pkg-config.
  # For scripts and capture reviews: Python with Pillow, numpy and PyYAML, ImageMagick, ffmpeg
  # and tokei. The SRD scripts still need pdftohtml from the machine.
  packages = with pkgs;
    [
      git
      pkg-config
      alejandra
      dbus
      (python3.withPackages (ps: with ps; [pillow numpy pyyaml]))
      imagemagick
      ffmpeg
      tokei
    ]
    ++ lib.optionals stdenv.isLinux [util-linux fontconfig freetype libxkbcommon wayland libxcb vulkan-loader];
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
  # in their place.
  enterShell = ''
    ln -sfn ${gpui} "$DEVENV_ROOT/.devenv/gpui"
    ln -sfn ${gpuiKit} "$DEVENV_ROOT/.devenv/gpui-kit"
    # Offload checks the transfer. Also check that Cargo can detect restored
    # inputs in this checkout, including when the command runs on the sender.
    if [ -n "''${OFFLOAD_INPUT_LIST:-}" ]; then
      ${pkgs.python3}/bin/python3 "$DEVENV_ROOT/scripts/build_inputs.py" || exit 1
    fi
    ${lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''export PATH="${cargo}/bin:$PATH"''}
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
  # Tests enable GPUI's test-support feature. Prepare the normal dependencies
  # too, so a new worktree can build the app without recompiling them.
  scripts.audit-warm.exec = "cargo build --locked && cargo test --locked --no-run && check";
  # The GPUI page tests and their captures (`src/gui/`). Captures land in
  # artifacts/screenshots/gpui/. `gui-test [--fast] [filter] [test args]`: the filter defaults to `gui::`,
  # for example `gui-test gui::pages::run -- --nocapture`.
  scripts.gui-test.exec = ''
    if [ "''${1:-}" = "--fast" ]; then
      export SPLAT_GUI_FAST=1
      shift
    fi
    filter="''${1:-gui::}"
    if [ "$#" -gt 0 ]; then
      shift
    fi
    if [ "''${1:-}" = "--" ]; then
      shift
    fi
    cargo test --locked --package splat --lib -- "$filter" "$@"
    status=$?
    if [ "''${SPLAT_GUI_FAST:-}" = 1 ]; then
      echo "Fast run without review images. Layout findings in $PWD/artifacts/screenshots/gpui-fast"
    else
      echo "Captures: $PWD/artifacts/screenshots/gpui"
    fi
    exit "$status"
  '';
  enterTest = "cargo test --locked";
}
