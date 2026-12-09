FROM giligili-ci-local-ubuntu-runner:latest
RUN apt-get update && apt-get install -y --no-install-recommends openssh-client && rm -rf /var/lib/apt/lists/*
COPY run.sh unix.sh prune.sh prune-windows.ps1 /ci/
ENTRYPOINT ["/bin/bash", "/ci/run.sh"]
