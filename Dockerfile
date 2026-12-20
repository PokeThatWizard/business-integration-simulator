FROM rust:1.100.1-slim-bookworm@sha256:47145dcd375f5f2a29b245a79009b5a341c6001cf42e9bff5f5e5ab9f4abf16a AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
RUN cargo build --locked --release --bin bis

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
COPY --from=build /build/target/release/bis /usr/local/bin/bis
COPY examples/reporting-workflow.yaml /etc/bis/workflow.yaml
COPY LICENSE /usr/share/doc/bis/LICENSE
COPY examples/reporting.yaml /etc/bis/scenario.yaml
COPY examples/reporting-stateful.yaml /etc/bis/stateful.yaml
USER 10001:10001
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/bis", "--bind", "0.0.0.0"]
CMD ["--config", "/etc/bis/scenario.yaml"]
