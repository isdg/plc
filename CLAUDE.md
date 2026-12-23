# plc

## Versioning

- The version is `x.y.z` in `[workspace.package]` of `Cargo.toml`, one for
  every crate; the bar shows it.
- Every landing on `main` bumps z by one, in the landing's last commit:
  edit `Cargo.toml`, then `cargo update --workspace --offline` for the lock.
- If the rebase onto `origin/main` conflicts on it, take `origin/main`'s
  value plus one.
- y and x are the user's to bump; zero what follows.
