# bootc status fixtures

Documents in the `org.containers.bootc/v1` shape that `bootc status --json` prints.

- `not-booted.json` is real output. It comes from `bootc 1.17.1` in the
  `quay.io/almalinuxorg/almalinux-bootc:10-kitten` container, which is not a
  booted system (see `scripts/capture-not-booted.sh`).
- `real-*.json` are real output from a booted system, captured by the
  `vm-check` job (when present).
- All other files are written by hand to the stable schema in
  `tests/schema/host-v1.schema.json`. The test `schema_matches_fixtures`
  checks each one against that schema. They show one state each; they are
  not captures.
- `malformed.json` and `not-bootc-api.json` are bad on purpose.
