FROM rust:1.100.1-slim-bookworm@sha256:47145dcd375f5f2a29b245a79009b5a341c6001cf42e9bff5f5e5ab9f4abf16a AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY examples/ examples/
RUN cargo build --locked --release --bin bis
COPY examples/reporting.openapi.yaml ./
RUN ./target/release/bis --import-openapi reporting.openapi.yaml --output imported.json

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
LABEL org.opencontainers.image.source="https://github.com/PokeThatWizard/business-integration-simulator"
COPY --from=build /build/target/release/bis /usr/local/bin/bis
COPY --from=build /build/reporting.openapi.yaml /etc/bis/reporting.openapi.yaml
COPY --from=build /build/imported.json /etc/bis/imported.json
COPY examples/reporting-fees.yaml /etc/bis/fees.yaml
COPY examples/fees-v1.bis examples/fees-v2.bis examples/fees-v1.yaml examples/fees-v2.yaml /etc/bis/
COPY examples/reporting-references.yaml /etc/bis/references.yaml
COPY examples/reporting-rules.yaml /etc/bis/rules.yaml
COPY examples/reporting-messaging.yaml /etc/bis/messaging.yaml
COPY examples/reporting-workflow.yaml /etc/bis/workflow.yaml
COPY examples/authentication.yaml /etc/bis/authentication.yaml
COPY examples/resilience.yaml /etc/bis/resilience.yaml
COPY LICENSE /usr/share/doc/bis/LICENSE
COPY examples/reporting.yaml /etc/bis/scenario.yaml
COPY examples/reporting-stateful.yaml /etc/bis/stateful.yaml
RUN mkdir -p /var/lib/bis && chown 10001:10001 /var/lib/bis
USER 10001:10001
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/bis", "--bind", "0.0.0.0"]
CMD ["--config", "/etc/bis/scenario.yaml"]
