# A host as devbox v2.12.0 left it

What release v2.12.0 wrote on a server where it took a development VM that was already
there (its `up --adopt`, on a host moi manages, behind Dokploy's Traefik): `state.json` holds
every file with its mode and owner, and the VM's Incus configuration, devices and snapshots.
Recorded by running v2.12.0's own `up` on the fake machine, with the fakes' values.

It has what later releases no longer write: a `backup/` directory with its manifest, and a VM
that devbox did not create. `tests/rust/tests/suite/update.rs` runs the unattended update's
`devbox up --yes --keep-asleep` on it and checks that nothing is asked, that the VM and
`backup/` are left alone, and that the files v2.12.0 reads are unchanged, so that it can
still go back.
