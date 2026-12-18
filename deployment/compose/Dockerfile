FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl libstdc++6 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 10001 --create-home mash \
    && install -d -o mash -g mash /var/lib/mash /etc/mash
COPY --chmod=755 bin/mash-server /usr/local/bin/mash-server
COPY --from=mash-notices /THIRD_PARTY_NOTICES.txt /usr/share/doc/mash/THIRD_PARTY_NOTICES.txt
COPY --chmod=755 entrypoint.sh /usr/local/bin/mash-entrypoint
USER mash
ENV HOME=/home/mash
EXPOSE 8787
ENTRYPOINT ["mash-entrypoint"]
