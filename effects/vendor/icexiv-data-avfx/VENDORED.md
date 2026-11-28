# Vendored `icexiv-data` AVFX fork

Snapshot of `icexiv/icexiv-data` at `7fa1b24b9cac1b9892e8f6cdf290eb857fc9c08d`
(the revision used by `effects` and `effects/scene`), with one local change:

- `src/formats/avfx/sim/line.rs`: simple Line (`Smpl`) accepts `SIDT` 1..=5
  and `bBnP`. `powder::SimpleSlot` already evaluates all of those direction
  modes; the previous gate rejected them before line geometry was produced.

Everything else is upstream. Keep this directory in sync with the pinned
revision when either dependency is upgraded.
