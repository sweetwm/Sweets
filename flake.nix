{
  description = "Sweets - Dynamic Wayland Compositor";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = {
    self,
    nixpkgs,
  }: let
    systems = ["x86_64-linux" "aarch64-linux"];
    forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
  in {
    packages = forAllSystems (pkgs: {
      sweets = pkgs.callPackage ./nix/package.nix {};
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.sweets;
    });

    overlays.default = final: _prev: {
      sweets = final.callPackage ./nix/package.nix {};
    };

    nixosModules.default = import ./nix/module.nix self;

    # `nix develop` (or direnv): native libraries + pkg-config for cargo on NixOS.
    # The Rust toolchain comes from rustup.
    devShells = forAllSystems (pkgs: {
      default = pkgs.mkShell {
        inputsFrom = [self.packages.${pkgs.stdenv.hostPlatform.system}.sweets];
        packages = [pkgs.cargo-deny];
        # Lets `cargo run` binaries dlopen() libEGL/libwayland-client
        LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath [pkgs.libglvnd pkgs.wayland];
      };
    });

    checks = forAllSystems (pkgs: {
      sweets = self.packages.${pkgs.stdenv.hostPlatform.system}.sweets;
    });

    formatter = forAllSystems (pkgs: pkgs.alejandra);
  };
}
