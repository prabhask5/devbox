# Docker's answers

What `docker inspect` and `docker network inspect` print on a host with Traefik, for the tests of how `devbox up` finds Traefik's network (`tests/rust/src/hosts.rs`, `docker`). Each directory is one host: `containers.json` is `docker inspect` of every running container, `networks.json` is `docker network inspect` of every network.

They keep the shape and the fields devbox reads of Docker 29.1.3's answers as recorded on a Dokploy host under Docker Swarm, with names, addresses and ids replaced, and every other field left out.

| Host | Traefik | Its networks |
|---|---|---|
| `dokploy` | Dokploy's, without Swarm | `dokploy-network` (bridge) |
| `dokploy-swarm` | Dokploy's, under Swarm | `dokploy-network` (overlay), `homelab` (bridge) |
| `overlay-only` | Dokploy's, under Swarm | `dokploy-network` (overlay) |
| `traefik` | the owner's, `edge` | `proxy`, `apps` (bridges); the file provider routes to a container on `apps` |
| `two-bridges` | the owner's, `proxy` | `front`, `back` (bridges), each with one labelled container |
