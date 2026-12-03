{
  description = "Gazebo Harmonic runtime for Factory-Sim's optional physics backend";

  inputs.ros.url = "github:lopsided98/nix-ros-overlay/master";
  inputs.nixpkgs.follows = "ros/nixpkgs";

  outputs = { ros, nixpkgs, ... }: {
    packages = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (system:
      let
        pkgs = import nixpkgs { inherit system; overlays = [ ros.overlays.default ]; };
        gazebo = pkgs.rosPackages.jazzy.buildEnv {
          paths = with pkgs.rosPackages.jazzy; [ gz-sim-vendor gz-launch-vendor ];
        };
      in {
        default = pkgs.runCommand "factory-gazebo-harmonic" {
          nativeBuildInputs = [ pkgs.makeWrapper ];
        } ''
          mkdir -p "$out/bin"
          makeWrapper ${gazebo}/bin/python3 "$out/bin/factory-gazebo-python" \
            --prefix PYTHONPATH : "${gazebo}/lib/python" \
            --prefix LD_LIBRARY_PATH : "${gazebo}/lib:${pkgs.stdenv.cc.cc.lib}/lib"
          makeWrapper ${gazebo}/bin/gz "$out/bin/gz" \
            --prefix LD_LIBRARY_PATH : "${gazebo}/lib:${pkgs.stdenv.cc.cc.lib}/lib"
        '';
      });
  };
}
