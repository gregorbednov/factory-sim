{ lib, rustPlatform, makeWrapper, makeDesktopItem, copyDesktopItems, pkg-config,
  vulkan-loader, libglvnd, wayland, dbus, libxkbcommon, libx11, libxcursor,
  libxi, libxrandr, libxcb, zenity, xdg-utils }:

rustPlatform.buildRustPackage {
  pname = "factory-sim";
  version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ./examples ./packaging/factory-sim.svg ];
  };
  cargoLock.lockFile = ./Cargo.lock;
  env.FACTORY_SIM_NIX_PACKAGE = "1";
  buildFeatures = [ "desktop-package" ];
  cargoBuildFlags = [ "--bin" "factory-sim" ];
  cargoTestFlags = [ "--bin" "factory-sim" ];

  nativeBuildInputs = [ makeWrapper copyDesktopItems pkg-config ];
  buildInputs = [ wayland ];
  desktopItems = [ (makeDesktopItem {
    name = "factory-sim";
    desktopName = "Factory Sim";
    exec = "factory-sim";
    icon = "factory-sim";
    categories = [ "Science" "Engineering" ];
  }) ];

  postInstall = ''
    install -Dm644 packaging/factory-sim.svg "$out/share/icons/hicolor/scalable/apps/factory-sim.svg"
    wrapProgram "$out/bin/factory-sim" \
      --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath [
        vulkan-loader libglvnd wayland dbus libxkbcommon libx11 libxcursor libxi libxrandr libxcb
      ]}:/run/opengl-driver/lib" \
      --suffix PATH : "${lib.makeBinPath [ zenity xdg-utils ]}"
  '';

  meta = {
    description = "Industrial process simulator and desktop studio";
    mainProgram = "factory-sim";
    platforms = [ "x86_64-linux" "aarch64-linux" ];
  };
}
