{
  description = "DMRun — native client package and fast Rust/TypeScript/BYOND development shell";

  inputs = {
    # Uses the host NixOS nixpkgs registry by default (zero extra download) and
    # falls back to nixpkgs-unstable on standalone Nix installations.
    nixpkgs.url = "nixpkgs";
  };

  outputs =
    { self, nixpkgs }:
    let
      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs supportedSystems;
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
          dmrun-client = pkgs.callPackage ./nix/client.nix { source = self; };
        in
        {
          inherit dmrun-client;
          default = dmrun-client;
        }
      );

      apps = forAllSystems (system: {
        dmrun-client = {
          type = "app";
          program = "${self.packages.${system}.dmrun-client}/bin/dmrun-client";
          meta.description = "DMRun native Rust desktop client";
        };
        default = self.apps.${system}.dmrun-client;
      });

      devShells = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
        in
        {
          default = pkgs.mkShell {
            name = "dmrun-dev";

            packages = with pkgs; [
              # Fast linkers & native C/C++ build dependencies
              mold
              lld
              clang
              gnumake
              pkg-config

              # Rust compiler & velocity tooling
              rustc
              cargo
              sccache
              cargo-nextest

              # Sandbox, browser client, scripting & benchmarking utilities
              bubblewrap
              nodejs_22
              python3
              ripgrep
              hyperfine
            ];

            shellHook = ''
              if [ -f ./scripts/dev-env.sh ]; then
                # shellcheck disable=SC1091
                source ./scripts/dev-env.sh
              fi
            '';
          };
        }
      );
    };
}
