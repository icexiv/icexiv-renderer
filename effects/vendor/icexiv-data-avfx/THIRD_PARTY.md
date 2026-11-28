# Third-party provenance

This repository contains project-authored Rust code. It does not vendor a copy
of a third-party source tree; dependencies are resolved by Cargo and retain
their own licenses.

## Physis

The `physis` crate provides SqPack, resource and several format primitives. It
is pinned to upstream [`redstrate/Physis`](https://github.com/redstrate/Physis)
commit `3f1f6534644e1cbbb40c8338856f394450b243bd`; there is no fork or Cargo
patch. Physis is GPL-3.0 (its source headers say GPL-3.0-or-later). This
document does not relicense Physis or the project-authored code.

## Other dependencies

All other crates are consumed through Cargo. See `Cargo.lock` and each
package's own license. Review dependency licenses before publishing or
distributing artifacts.
