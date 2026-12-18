{ lib, rustPlatform, makeWrapper, makeDesktopItem, copyDesktopItems, pkg-config,
  vulkan-loader, libglvnd, wayland, dbus, libxkbcommon, libx11, libxcursor,
  libxi, libxrandr, libxcb, zenity, xdg-utils, python3, nautilusAdapter ? null, headless ? false }:

rustPlatform.buildRustPackage {
  pname = "factory-sim";
  version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [ ./LICENSE ./NOTICE ./THIRD_PARTY_LICENSES.txt ./Cargo.toml ./Cargo.lock ./crates ./docs/benchmarks/reference-round-trip-convergence.json ./build.rs ./adapters/nautilus/REVISION ./adapters/gazebo/worker.py ./adapters/gazebo/workcell.py ./adapters/robotics/kinematics.py ./adapters/robotics/ruckig_controller.py ./adapters/fmi/worker.py ./src ./examples ./equipment/native-catalog.json (lib.fileset.difference ./equipment/industrial ./equipment/industrial/kuka-kr6r900sixx-1.0.0.equipment.factory) ./equipment/experimental ./packaging/factory-sim.svg ./packaging/application-x-factory.xml
      (if nautilusAdapter != null then ./packaging/test-nautilus.py else lib.fileset.empty)
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;
  env.FACTORY_SIM_NIX_PACKAGE = "1";
  buildNoDefaultFeatures = headless;
  buildFeatures = lib.optional (!headless) "equipment-wasm" ++ lib.optional (nautilusAdapter != null) "plc-nautilus";
  cargoBuildFlags = [ "--bin" "factory-sim" ];
  cargoTestFlags = [ "--bin" "factory-sim" ];

  nativeBuildInputs = lib.optionals (!headless) [ makeWrapper copyDesktopItems pkg-config ];
  buildInputs = lib.optionals (!headless) [ wayland ];
  desktopItems = lib.optionals (!headless) [ (makeDesktopItem {
    name = "factory-sim";
    desktopName = "Factory Sim";
    exec = "factory-sim studio %f";
    mimeTypes = [ "application/x-factory" ];
    icon = "factory-sim";
    categories = [ "Science" "Engineering" ];
  }) ];

  postInstall = ''
    mkdir -p "$out/share/factory-sim"
    install -m 644 LICENSE NOTICE THIRD_PARTY_LICENSES.txt "$out/share/factory-sim/"
    cp -r equipment/industrial equipment/experimental examples/robotics "$out/share/factory-sim/"
  '' + lib.optionalString (nautilusAdapter != null) ''
    ln -s ${nautilusAdapter}/lib/libfactory_nautilus.so "$out/bin/libfactory_nautilus.so"
    mkdir -p "$out/share/factory-sim"
    cp -r examples/commissioning "$out/share/factory-sim/"
    ln -s ${nautilusAdapter}/share/licenses/factory-nautilus "$out/share/factory-sim/licenses"
  '' + lib.optionalString (!headless) ''
    install -Dm644 packaging/application-x-factory.xml "$out/share/mime/packages/application-x-factory.xml"
    install -Dm644 packaging/factory-sim.svg "$out/share/icons/hicolor/scalable/apps/factory-sim.svg"
    wrapProgram "$out/bin/factory-sim" \
      --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath [
        vulkan-loader libglvnd wayland dbus libxkbcommon libx11 libxcursor libxi libxrandr libxcb
      ]}:/run/opengl-driver/lib" \
      --suffix PATH : "${lib.makeBinPath [ zenity xdg-utils ]}"
  '';

  doInstallCheck = nautilusAdapter != null;
  installCheckPhase = lib.optionalString (nautilusAdapter != null) ''
    runHook preInstallCheck
    ${python3.interpreter} packaging/test-nautilus.py \
      "$out/bin/factory-sim" "$out/share/factory-sim" --license-dir licenses
    runHook postInstallCheck
  '';

  meta = {
    license = lib.licenses.asl20;
    description = "Industrial process simulator and desktop studio";
    mainProgram = "factory-sim";
    platforms = [ "x86_64-linux" "aarch64-linux" ];
  };
}
