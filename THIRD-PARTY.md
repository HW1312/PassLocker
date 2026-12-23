# Third-party components

- **EFF Large Wordlist** (`crates/vault-core/assets/eff_large_wordlist.txt`),
  Electronic Frontier Foundation, <https://www.eff.org/dice>, CC BY 3.0 US,
  used unchanged.
- **Public Suffix List**, included through `psl`, <https://publicsuffix.org>,
  MPL 2.0.
- **Lucide icons**, included through `gpui-kit-assets`, ISC license.
- All Rust dependencies are listed with their versions in `Cargo.lock`.
  `cargo deny check` verifies which licenses are allowed, based on `deny.toml`.
