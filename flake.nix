{
  description = "Sweets - Dynamic Wayland Compositor";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = {
    self,
    nixpkgs,
  }: let
    systems = [
      "x86_64-linux"
      "aarch64-linux"
    ];
    forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    buildIdentity = {
      sweetsBuildRevision =
        self.rev or (
          if self ? dirtyRev
          then builtins.replaceStrings ["-dirty"] [""] self.dirtyRev
          else null
        );
      sweetsBuildModified =
        if self ? rev
        then false
        else if self ? dirtyRev
        then true
        else null;
    };
  in {
    packages = forAllSystems (pkgs: {
      sweets = pkgs.callPackage ./nix/package.nix buildIdentity;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.sweets;
    });

    overlays.default = final: _prev: {
      sweets = final.callPackage ./nix/package.nix buildIdentity;
    };

    nixosModules.default = import ./nix/module.nix self;

    # `nix develop` (or direnv): native libraries + pkg-config for cargo on NixOS.
    # The Rust toolchain comes from rustup.
    devShells = forAllSystems (pkgs: {
      default = pkgs.mkShell {
        inputsFrom = [self.packages.${pkgs.stdenv.hostPlatform.system}.sweets];
        packages = with pkgs; [
          rustup
          cargo-deny
          shellcheck
          desktop-file-utils
          mandoc # mandoc -Tlint for the man pages
          (python3.withPackages (python: [python.pygobject3]))
          gobject-introspection
          gtk3 # private GTK/modal and portal fixtures
          gtk4 # private modal-parent fixture
          wayland-scanner
          wayland-protocols
          wayland-utils # wayland-info for protocol acceptance
          edid-decode # HDR capability checks against the parser
          libdrm.bin # modetest for connector property checks
          foot
          grim
          swaybg # background fixtures for blur acceptance
          xwayland
          xterm
          libx11
          libxrandr
          libxext
          libxfixes
          xprop
          xwininfo
          xeyes
          glib
        ];
        # Cargo artifacts also need these when run outside `nix develop`.
        # libGL is used by the private EGL fixtures; EGL/Wayland by Smithay.
        LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath [
          pkgs.libglvnd
          pkgs.wayland
          pkgs.libX11
        ];
        RUSTFLAGS = "-C link-arg=-Wl,-rpath,${
          pkgs.lib.makeLibraryPath [
            pkgs.libglvnd
            pkgs.wayland
          ]
        }";
        CARGO_BUILD_JOBS = "2";
      };
    });

    checks = forAllSystems (pkgs: {
      sweets = self.packages.${pkgs.stdenv.hostPlatform.system}.sweets;
    });

    formatter = forAllSystems (pkgs: pkgs.alejandra);
  };
}
