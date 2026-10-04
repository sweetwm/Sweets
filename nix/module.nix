# NixOS module: `programs.sweets.enable = true;`
self: {
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.programs.sweets;
in {
  options.programs.sweets = {
    enable = lib.mkEnableOption "the Sweets Wayland compositor";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.sweets;
      defaultText = lib.literalExpression "sweets.packages.\${system}.sweets";
      description = "Sweets package to use";
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [cfg.package];

    # Login-manager entries ("Sweets", "Sweets (Debug Log)")
    services.displayManager.sessionPackages = [cfg.package];

    # sweets-session.target, started by Sweets so user services
    # (portals, bars, notification daemons) follow the compositor
    systemd.packages = [cfg.package];

    # Sweets ships sweets-portals.conf: GTK by default, wlr for screenshots and screen sharing
    xdg.portal = {
      enable = lib.mkDefault true;
      configPackages = [cfg.package];
      extraPortals = [pkgs.xdg-desktop-portal-gtk];
      wlr.enable = lib.mkDefault true;
    };

    hardware.graphics.enable = lib.mkDefault true;
    programs.xwayland.enable = lib.mkDefault true;
    security.polkit.enable = lib.mkDefault true;
  };
}
