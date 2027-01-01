{
  description = "plc: the palace notes CLI and its language server";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs = { self, nixpkgs }:
    let
      systems = [ "aarch64-darwin" "aarch64-linux" "x86_64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems
        (system: f nixpkgs.legacyPackages.${system});
      cargo = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      build = pkgs: pname: crates: more:
        let flags = nixpkgs.lib.concatMap (crate: [ "-p" crate ]) crates;
        in pkgs.rustPlatform.buildRustPackage ({
          inherit pname;
          inherit (cargo.workspace.package) version;
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;
          cargoBuildFlags = flags;
          cargoTestFlags = flags;
        } // more);
    in
    {
      packages = forAll (pkgs: {
        default = build pkgs "plc"
          [
            "plc-core" "plc-cli" "plc-plugin" "plc" "plc-lsp"
            "plc-orphans" "plc-graph" "plc-ledger" "plc-bar"
            "plc-earth" "plc-random"
          ] { };
        # Apart, so that its speech engine can't break plc's build.
        plc-voice = build pkgs "plc-voice" [ "plc-voice" ] {
          nativeBuildInputs = [ pkgs.cmake ];
          dontUseCmakeConfigure = true;
        };
      });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          inputsFrom =
            builtins.attrValues self.packages.${pkgs.stdenv.hostPlatform.system};
          packages = with pkgs; [ rust-analyzer clippy rustfmt ];
        };
      });
    };
}
