{
  description = "plc: the palace notes CLI and its language server";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs = { self, nixpkgs }:
    let
      systems = [ "aarch64-darwin" "aarch64-linux" "x86_64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems
        (system: f nixpkgs.legacyPackages.${system});
      cargo = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      crates = [
        "-p" "plc" "-p" "plc-lsp" "-p" "plc-plugin" "-p" "plc-voice"
      ];
    in
    {
      packages = forAll (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "plc";
          inherit (cargo.workspace.package) version;
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;
          cargoBuildFlags = crates;
          cargoTestFlags = crates;
          # plc-voice builds its speech engine with cmake; plc is cargo's.
          nativeBuildInputs = [ pkgs.cmake ];
          dontUseCmakeConfigure = true;
        };
      });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          inputsFrom =
            [ self.packages.${pkgs.stdenv.hostPlatform.system}.default ];
          packages = with pkgs; [ rust-analyzer clippy rustfmt ];
        };
      });
    };
}
