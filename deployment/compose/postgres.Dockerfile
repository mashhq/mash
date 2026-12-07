# PostgreSQL with one TimescaleDB version, for the Mash service.
#
# Timescale's image carries every TimescaleDB release since 2.10 so that any
# older database can be upgraded in place: about 1.4 GB of libraries and
# upgrade scripts. Mash pins one version and creates the extension at exactly
# that version, so none of the others is ever loaded. This image is Timescale's
# own, byte for byte, with those unused files left out; nothing is compiled or
# changed. Moving Mash to a newer TimescaleDB means building this image from
# the newer upstream image with both versions kept for one release.
ARG TIMESCALEDB_IMAGE=timescale/timescaledb:2.32.2-pg17@sha256:844aeb5302947ea03687b2d36e385632095b1aaf5c13ecea5380b25856ea33bc
FROM ${TIMESCALEDB_IMAGE} AS upstream
ARG TIMESCALEDB_VERSION=2.32.2
RUN set -eu; \
    cd /usr/local/lib/postgresql; \
    test -f "timescaledb-$TIMESCALEDB_VERSION.so"; \
    test -f "timescaledb-tsl-$TIMESCALEDB_VERSION.so"; \
    find . -maxdepth 1 -name 'timescaledb-*.so' \
        ! -name "timescaledb-$TIMESCALEDB_VERSION.so" \
        ! -name "timescaledb-tsl-$TIMESCALEDB_VERSION.so" -delete; \
    cd /usr/local/share/postgresql/extension; \
    test -f "timescaledb--$TIMESCALEDB_VERSION.sql"; \
    find . -maxdepth 1 -name 'timescaledb--*.sql' \
        ! -name "timescaledb--$TIMESCALEDB_VERSION.sql" -delete
COPY LICENSE-TIMESCALE /usr/share/licenses/timescaledb/LICENSE-TIMESCALE

# One layer holding only what is left, with the upstream image's settings.
FROM scratch
COPY --from=upstream / /
ENV PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    LANG=en_US.utf8 \
    PG_MAJOR=17 \
    PGDATA=/var/lib/postgresql/data
LABEL org.opencontainers.image.title="PostgreSQL with TimescaleDB for Mash" \
      org.opencontainers.image.description="Timescale's timescaledb image with only TimescaleDB 2.32.2. TimescaleDB's TSL modules are under the Timescale License, in /usr/share/licenses/timescaledb." \
      org.opencontainers.image.licenses="PostgreSQL AND Apache-2.0 AND LicenseRef-Timescale"
VOLUME /var/lib/postgresql/data
STOPSIGNAL SIGINT
EXPOSE 5432
ENTRYPOINT ["docker-entrypoint.sh"]
CMD ["postgres"]
