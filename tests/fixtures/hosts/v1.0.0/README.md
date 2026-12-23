# A host as devbox v1.0.0 left it

What release v1.0.0 wrote on a server that moi manages, behind Dokploy's Traefik, with the
VM it created: `state.json` holds every file `up` wrote, with its mode and owner, and the VM's
Incus configuration and devices. Recorded by running v1.0.0's own `up` on the fake machine,
with the fakes' values.

`tests/rust/tests/suite/update.rs` runs the unattended update's `devbox up --yes --keep-asleep` on
it and checks that nothing is asked, that the VM and the host's files are left alone, and that
the files v1.0.0 reads hold no key it does not know, so that it can still go back.
