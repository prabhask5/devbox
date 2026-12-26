# The "VM" of the container tests (tests/container): the real OpenSSH server and the real Rex,
# as `devbox up` installs them, without systemd (systemctl here runs the one service there is). Pinned: the base by digest, Rex by its .deb's
# SHA-256 from its apt repository (ARCHITECTURE.md § Outside programs).
FROM ubuntu:24.04@sha256:168a88cc61bdd95c8f871e3903d4e0a525e340c2b28a70dadd6d1503ecc7c391

ARG TARGETARCH
ARG REX_VERSION=1.0.1
ARG REX_SHA256_amd64=184bdd3c16baac8f9aa5b9624b129962ad3e9e6b717b13a6388be1ee07a13810
ARG REX_SHA256_arm64=17e27134ab9568cac696ab0661597b4d7789d606fb035dc684b6e2d9e86f280a

RUN apt-get update \
 && apt-get install -y --no-install-recommends openssh-server openssh-client ca-certificates curl socat sudo iproute2 iptables git procps \
 && curl -fsSL -o /tmp/rex.deb "https://dl.superlogical.com/public/pkgs/rex/apt/pool/main/r/rex/rex_${REX_VERSION}_${TARGETARCH}.deb" \
 && eval "sum=\$REX_SHA256_${TARGETARCH}" && echo "$sum  /tmp/rex.deb" | sha256sum -c - \
 && apt-get install -y --no-install-recommends /tmp/rex.deb \
 && rm -rf /tmp/rex.deb /var/lib/apt/lists/*

RUN (id -u dev >/dev/null 2>&1 || useradd -m -u 1000 -s /bin/bash dev 2>/dev/null || (userdel -r ubuntu && useradd -m -u 1000 -s /bin/bash dev)) \
 && mkdir -p /home/dev/.ssh /run/sshd /run/user/1000 && chmod 700 /home/dev/.ssh /run/user/1000 \
 && touch /home/dev/.ssh/authorized_keys && chmod 600 /home/dev/.ssh/authorized_keys \
 && chown -R dev:dev /home/dev /run/user/1000 \
 && ssh-keygen -A

# The user's services: devrexd's, which the gateway brings.
COPY systemctl /usr/local/bin/systemctl
