FROM rust:1-bookworm AS construction
WORKDIR /src
COPY . .
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends tzdata ca-certificates && rm -rf /var/lib/apt/lists/*
ENV TZ=Europe/Paris ADRESSE=0.0.0.0:8080
COPY --from=construction /src/target/release/gestion-asso /usr/local/bin/gestion-asso
USER 65534:65534
EXPOSE 8080
CMD ["gestion-asso"]
