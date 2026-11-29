{
  description = "Factory Sim desktop studio";
  inputs.nixpkgs.url = "tarball+https://channels.nixos.org/nixos-unstable/nixexprs.tar.xz";

  outputs = { nixpkgs, ... }: {
    packages = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
        studio = pkgs.callPackage ./package.nix {};
      in {
        factory-sim = studio;
        default = studio;
      });
  };
}
