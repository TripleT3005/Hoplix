# Garage

FROM dxflrs/garage:v2.1.0 AS garage

# Base

FROM debian:13

LABEL project="hoplix" \
      purpose="S3 server with SigV4 checks (Garage)"

COPY --from=garage /garage /usr/local/bin/garage
COPY entrypoint.sh /opt/hoplix/entrypoint.sh
RUN chmod 755 /opt/hoplix/entrypoint.sh

EXPOSE 3900

VOLUME ["/state", "/var/lib/garage/meta", "/var/lib/garage/data"]

HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --start-interval=1s \
    CMD test -f /run/hoplix-ready

ENTRYPOINT ["/opt/hoplix/entrypoint.sh"]
