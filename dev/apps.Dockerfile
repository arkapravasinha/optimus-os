# The test image with one app of each older kind, installed the way the store does it.
FROM optimus-dev
USER root
RUN apt-get update -q && apt-get install -y -q --no-install-recommends openscad vlc arduino libatk-wrapper-java-jni && rm -rf /var/lib/apt/lists/*
