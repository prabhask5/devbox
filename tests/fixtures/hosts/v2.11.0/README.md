# A host set up by devbox 2.11.0

`files.json` is what devbox 2.11.0 left in `/etc/devbox` and `/var/lib/devbox` on the test host
(`tests/rust/src/hosts.rs`) after `devbox up` and a second `up` that changed the VM: each path
with its mode and content. It includes what later releases no longer write: a `backup/`
directory with its manifest, and `pre-up-snapshot.json`.

`tests/rust/tests/setup.rs` puts it on a fake machine and checks that the unattended
`devbox up --yes --keep-asleep` of an update finds nothing to change, and that what this
release writes for the same host is byte for byte what 2.11.0 wrote, so that a rollback to
2.11.0 reads it.
