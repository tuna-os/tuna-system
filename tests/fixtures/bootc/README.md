# bootc status fixtures

Documents in the `org.containers.bootc/v1` shape that `bootc status --json` prints.

- `not-booted.json` is real output. It comes from `bootc 1.17.1` in the
  `quay.io/almalinuxorg/almalinux-bootc:10-kitten` container, which is not a
  booted system (see `scripts/capture-not-booted.sh`).
- `real-*.json` are real output from a booted system.
  `real-went-back.json` is `bootc 1.17.5` on `yellowfin:gnome-20261220` in a
  virtual machine on 2026-12-22, after an update and going back. The image
  names are those of the test registry.
- We wrote all other files by hand to the stable schema in
  `tests/schema/host-v1.schema.json`. The test `schema_matches_fixtures`
  checks each one against that schema. They show one state each; they are
  not captures.
- `malformed.json` and `not-bootc-api.json` are bad on purpose.
