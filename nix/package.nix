{
  lib,
  rustPlatform,
  pkg-config,
  installShellFiles,
  versionCheckHook,
  libglvnd,
  libinput,
  libxkbcommon,
  libgbm,
  libdrm,
  pango,
  cairo,
  glib,
  seatd,
  systemd,
  wayland,
  sweetsBuildRevision ? null,
  sweetsBuildModified ? null,
}: let
  cargoToml = lib.importTOML ../Cargo.toml;
in
  assert lib.assertMsg (lib.versionAtLeast libinput.version "1.23") "Sweets requires libinput >= 1.23";
    rustPlatform.buildRustPackage {
      pname = "sweets";
      inherit (cargoToml.package) version;

      # Only what the build needs
      src = lib.fileset.toSource {
        root = ../.;
        fileset = lib.fileset.unions [
          ../Cargo.toml
          ../Cargo.lock
          ../build.rs
          ../src
          ../crates
          ../config
          ../packaging
          ../tests
        ];
      };

      cargoLock = {
        lockFile = ../Cargo.lock;
        # Git dependencies need a hash. Update it when the smithay rev in Cargo.toml changes:
        # set it to lib.fakeHash, build, and copy the hash from the error.
        outputHashes = {
          "smithay-0.7.0" = "sha256-Z89Fjz5IhhxSrVGHtY3NKSOzVeu6p5MwGYJhNtaBXQ0=";
        };
      };

      cargoBuildFlags = ["--workspace"];
      cargoTestFlags = ["--workspace" "--all-targets"];

      nativeBuildInputs = [
        pkg-config
        installShellFiles
        rustPlatform.bindgenHook
      ];

      buildInputs = [
        libglvnd # libEGL
        libinput
        libxkbcommon
        libgbm
        libdrm
        pango
        cairo
        glib
        seatd # libseat
        systemd # libudev
        wayland
      ];

      env =
        {
          # smithay dlopen()s libEGL and libwayland-client at runtime. Linking them
          # explicitly puts them in the binary's RPATH so dlopen() finds them on NixOS.
          RUSTFLAGS = toString (map (arg: "-C link-arg=" + arg) [
            "-Wl,--push-state,--no-as-needed"
            "-lEGL"
            "-lwayland-client"
            "-Wl,--pop-state"
          ]);
        }
        // lib.optionalAttrs (sweetsBuildRevision != null) {
          SWEETS_BUILD_REVISION = sweetsBuildRevision;
        }
        // lib.optionalAttrs (sweetsBuildModified != null) {
          SWEETS_BUILD_MODIFIED =
            if sweetsBuildModified
            then "true"
            else "false";
        };

      doCheck = true;

      postInstall = ''
        # Loaded as the base layer before ~/.config/sweets/sweets.lua
        # (Sweets looks for <prefix>/share/sweets/sweets.lua next to its binary)
        install -Dm644 config/sweets.lua -t $out/share/sweets
        install -Dm644 config/shaders/*.glsl -t $out/share/sweets/shaders
        installManPage packaging/man/sweets.1 packaging/man/sweets-session.1

        install -Dm644 packaging/sweets.desktop packaging/sweets-debug.desktop \
          -t $out/share/wayland-sessions
        install -Dm644 packaging/systemd/sweets-session.target -t $out/lib/systemd/user
        install -Dm644 packaging/xdg-desktop-portal/sweets-portals.conf \
          -t $out/share/xdg-desktop-portal
      '';

      postFixup = ''
        # Display managers don't always search PATH; point the sessions at this build
        for f in $out/share/wayland-sessions/*.desktop; do
          # Matches both Exec= and TryExec=
          substituteInPlace "$f" --replace-fail "=sweets-session" "=$out/bin/sweets-session"
        done
      '';

      nativeInstallCheckInputs = [versionCheckHook];
      doInstallCheck = true;
      versionCheckProgramArg = "--version";

      passthru.providedSessions = ["sweets"];

      meta = {
        description = cargoToml.package.description;
        homepage = "https://github.com/naurissteins/Sweets";
        license = lib.licenses.gpl3Plus;
        mainProgram = "sweets";
        platforms = lib.platforms.linux;
      };
    }
