# Entry point for NixOS configurations that do not use flakes.
{ system ? builtins.currentSystem }:
let
  pin = (builtins.fromJSON (builtins.readFile ./flake.lock)).nodes.nixpkgs.locked;
  pkgs = import (builtins.fetchTarball { inherit (pin) url; sha256 = pin.narHash; }) { inherit system; };
in
pkgs.callPackage ./package.nix {}
