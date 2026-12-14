# One image: the server (API, worker and migrations), the built web app and ffmpeg.
# `looptake-server serve` (the default) runs a whole instance in one process; `api`, `worker` and
# `migrate` split it for a deployment that scales each on its own.

FROM node:22-trixie-slim AS web
WORKDIR /src/apps/web
COPY apps/web/package.json apps/web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY apps/web/ ./
RUN npm run build

FROM rust:1.100-trixie AS build
WORKDIR /src
COPY . .
# Cargo trusts file times, and the cached target can be newer than this checkout: touch our
# sources so they always rebuild. Dependencies stay cached.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    find apps crates tests -name '*.rs' -exec touch {} + \
 && cargo build --release --locked -p looptake-server \
 && install -D target/release/looptake-server /out/looptake-server

FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates ffmpeg tini \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /var/lib/looptake looptake \
 && mkdir -p /var/lib/looptake/render /var/lib/looptake/media \
 && chown -R looptake /var/lib/looptake
COPY --from=build /out/looptake-server /usr/local/bin/
# The server reads the app from `apps/web/dist` under its working directory.
COPY --from=web /src/apps/web/dist /app/apps/web/dist
# The process names of Looptake Cloud's deployment, until it runs `looptake-server` itself.
RUN printf '#!/bin/sh\nset -e\nlooptake-server migrate\nexec looptake-server api\n' > /usr/local/bin/api-start \
 && printf '#!/bin/sh\nexec looptake-server worker "$@"\n' > /usr/local/bin/looptake-worker \
 && chmod 755 /usr/local/bin/api-start /usr/local/bin/looptake-worker
WORKDIR /app
USER looptake
ENV LOOPTAKE_BIND=0.0.0.0:8080 \
    LOOPTAKE_DATA_DIR=/var/lib/looptake \
    LOOPTAKE_RENDER_DIR=/var/lib/looptake/render \
    LOOPTAKE_MEDIA_DIR=/var/lib/looptake/media
EXPOSE 8080
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["looptake-server", "serve"]
