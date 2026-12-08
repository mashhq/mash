# The Mash Insights runtime: charts and numerical analysis for the Mash server,
# built from the insights package beside this repository's server.
FROM ghcr.io/astral-sh/uv:0.12.1 AS uv

# The environment is built here and only it is carried over: the installer
# and its download cache, as large as the environment itself, stay behind.
FROM python:3.12-slim-bookworm AS build
COPY --from=uv /uv /usr/local/bin/uv
ENV UV_COMPILE_BYTECODE=1 \
    UV_LINK_MODE=copy \
    UV_NO_CACHE=1 \
    UV_PROJECT_ENVIRONMENT=/opt/insights \
    UV_PYTHON_DOWNLOADS=never
WORKDIR /src
# The locked dependencies first, so a change to the package alone reuses them.
COPY --from=insights pyproject.toml uv.lock ./
RUN uv sync --frozen --no-dev --no-install-project
COPY --from=insights src ./src
RUN uv sync --frozen --no-dev --no-editable
# NumPy, SciPy, scikit-learn and the rest ship their own test suites inside
# the installed package. Nothing here runs them.
RUN find /opt/insights/lib -type d \( -name tests -o -name test \) -prune -exec rm -rf {} +

# The same base image, so the environment's interpreter is where it expects.
FROM python:3.12-slim-bookworm
COPY --from=build /opt/insights /opt/insights
RUN useradd --uid 10002 --create-home insights \
    && install -d -o insights -g insights /var/lib/mash-insights
USER insights
# Saved reports, spooled requests and numba's compiled cache stay on the volume.
ENV HOME=/home/insights \
    NUMBA_CACHE_DIR=/var/lib/mash-insights/numba \
    OPENBLAS_NUM_THREADS=2 \
    OMP_NUM_THREADS=2 \
    MKL_NUM_THREADS=2
EXPOSE 8790
ENTRYPOINT ["/opt/insights/bin/mash-insights", "--serve", "0.0.0.0:8790", "--reports-root", "/var/lib/mash-insights/reports"]
