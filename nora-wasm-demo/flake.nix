{
  description = "nora-site-tools: Rust CLI to deploy static sites to Cloudflare Workers, publish Cargo packages to a static registry, and mesh sites";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs { inherit system; };
      tools = pkgs.rustPlatform.buildRustPackage {
        pname = "nora-site-tools";
        version = "0.1.0";
        src = ./tools-rs;
        cargoLock.lockFile = ./tools-rs/Cargo.lock;
      };
    in {
      packages.${system} = {
        default = tools;
        nora-site-tools = tools;
      };
      apps.${system}.default = {
        type = "app";
        program = "${tools}/bin/nora-site-tools";
      };
    };
}
