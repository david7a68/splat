{pkgs, ...}: {
  languages.rust = {
    enable = true;
    channel = "stable";
    version = "1.100.0";
    components = ["rust-src" "rustc" "cargo" "clippy" "rustfmt" "rust-analyzer"];

    # wild is for Linux only, and on aarch64 it needs the nightly channel, so other
    # Linux machines get mold. devenv permits only one linker: the two conditions
    # below must exclude each other.
    wild.enable = pkgs.stdenv.hostPlatform.isLinux && pkgs.stdenv.hostPlatform.isx86_64;
    mold.enable = pkgs.stdenv.hostPlatform.isLinux && !pkgs.stdenv.hostPlatform.isx86_64;
  };
}
