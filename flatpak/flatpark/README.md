# FlatPark draft

A draft of `registry/org.tunaos.System/` for flatpark/flatpark. Nothing here is submitted. The owner must approve the exact pull request first.

Do these before a submission:

1. A TunaOS image ships `tuna-system-helper`. Without it the app can only say that it cannot read the system.
2. Someone runs the app and the helper on a booted TunaOS system.
3. A release exists. Put its URL, SHA-256 and size in `org.tunaos.System.yml`. They are placeholders now.
4. Copy the desktop entry, the metainfo and the two icons from `data/` next to these files.
