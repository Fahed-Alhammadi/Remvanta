# The machine that runs the test PC of scripts/e2e-linux-pc.sh: QEMU with KVM, the tool
# that makes the first-start disk for a cloud image, and SSH to reach the PC.
FROM debian:13-slim
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      qemu-system-x86 qemu-utils cloud-image-utils genisoimage openssh-client curl ca-certificates \
    && rm -rf /var/lib/apt/lists/*
# pc-ssh "<command>": the command on the test PC, as its user.
RUN printf '#!/bin/sh\nexec ssh -q -i /cache/key -p 2222 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=5 tester@127.0.0.1 "$@"\n' > /usr/local/bin/pc-ssh \
    && chmod +x /usr/local/bin/pc-ssh
WORKDIR /work
