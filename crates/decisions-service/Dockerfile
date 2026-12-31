# syntax=docker/dockerfile:1
#
# Build from the top of the repository (the service is a member of the
# Cargo workspace there, and builds on the crates beside it), after
# building the web page, which the image carries:
#
#   npm ci && npm run build:decisions-web
#   docker build -f crates/decisions-service/Dockerfile -t decisions-service .
#
# For deployment, pin both base images by digest.

FROM rust:1-bookworm AS build
WORKDIR /src
# Only what the build needs; see Dockerfile.dockerignore.
COPY Cargo.toml Cargo.lock ./
# How the bundled SQLite is built (`LIBSQLITE3_FLAGS`), the same here as in
# every other build of the workspace.
COPY .cargo ./.cargo
COPY crates ./crates
# The app's crate is a member of the workspace, so Cargo reads its manifest
# to load the workspace. Its code is not needed here and is not copied: an
# empty library stands in for it, and it is never built.
COPY src-tauri/Cargo.toml ./src-tauri/Cargo.toml
RUN mkdir -p src-tauri/src && touch src-tauri/src/lib.rs
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p decisions-service \
    && install -D target/release/decisions-service /out/decisions-service \
    && install -d -o 65532 -g 65532 /out/data

# The web page, built beforehand into dist-decisions-web/ (it is not built
# here). Its entry is decisions.html; the service serves index.html at `/`,
# so the page is there under both names. This stage needs nothing from the
# Rust build, so the two run side by side.
FROM rust:1-bookworm AS site
RUN --mount=type=bind,target=/context \
    if [ ! -f /context/dist-decisions-web/decisions.html ]; then \
      echo "dist-decisions-web/decisions.html is missing. Build the web page first, at the top of the repository: npm ci && npm run build:decisions-web" >&2; \
      exit 1; \
    fi \
    && cp -R /context/dist-decisions-web /site \
    && cp /site/decisions.html /site/index.html

# glibc and libgcc only; no shell, no package manager. Runs as uid 65532.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/decisions-service /usr/local/bin/decisions-service
COPY --from=build --chown=65532:65532 /out/data /data
# The page's files, owned by root: the service reads them and cannot
# change them.
COPY --from=site /site /srv/site
# Inside the container the service listens on every address, on port 8080;
# publish that port on the host's loopback address only, behind the web
# server that holds the certificate.
ENV DECISIONS_BIND=0.0.0.0:8080 \
    DECISIONS_DB=/data/decisions.sqlite3 \
    DECISIONS_SITE_DIR=/srv/site
# The database lives here: a local volume, not a network file system.
VOLUME ["/data"]
EXPOSE 8080
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/decisions-service"]
CMD ["serve"]
