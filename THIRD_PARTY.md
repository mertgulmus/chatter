# Third-party code and artwork

- The original [KeyboardChatterBlocker](https://github.com/FreneticLLC/KeyboardChatterBlocker)
  is credited in [LICENSE](LICENSE).
- [xattr 0.2.3](third_party/xattr) is vendored for GPUI's archive dependency.
  The Linux build uses `ENODATA` for a missing attribute. Its
  [MIT](third_party/xattr/LICENSE-MIT) and
  [Apache 2.0](third_party/xattr/LICENSE-APACHE) licenses are included.
- GPUI Component Assets provides icons from [Lucide](docs/LICENSE-lucide).
- Source for the unmodified MPL-2.0 dependency
  [option-ext 0.2.0](https://crates.io/api/v1/crates/option-ext/0.2.0/download)
  is available from crates.io. The checksum is recorded in Cargo.lock.
- [Cargo.lock](Cargo.lock) records dependency versions and registry checksums.
  The Arch build generates a license inventory from the locked Linux workspace
  using [cargo-about](about.toml) and installs it under
  `/usr/share/licenses/chatter-daemon/NOTICES`. Review the generated notices
  before redistributing binaries. Some crates omit copyright information from
  registry archives and may require additional upstream attribution.

[Supplemental notices](docs/DEPENDENCY-NOTICES) include license texts from
the locked crate archives and their upstream repositories where the inventory
uses generic templates. Check these against the lockfile when updating crates.
