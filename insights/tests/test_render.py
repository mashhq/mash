import pytest

from mash.insights import render
from mash.insights.errors import AnalyticsError


def test_isolated_export_translates_timeout_and_rejects_invalid_stdout(monkeypatch):
    def timeout(*args, **kwargs):
        raise AnalyticsError("analysis_timeout", "Analysis reached its time limit.")

    monkeypatch.setattr(render, "invoke", timeout)
    with pytest.raises(AnalyticsError, match="export exceeded 30 seconds") as failure:
        render.render_chart({}, grammar="vega", format="svg")
    assert failure.value.code == "export_timeout"
    monkeypatch.setattr(render, "invoke", lambda *args, **kwargs: b"not an image")
    with pytest.raises(AnalyticsError, match="invalid image"):
        render.render_chart({}, grammar="vega", format="png")


def test_renderer_worker_disables_external_access_and_bounds_native_work(monkeypatch):
    configured = {}
    monkeypatch.setattr(
        render.vl_convert, "configure", lambda **settings: configured.update(settings)
    )
    monkeypatch.setattr(render.vl_convert, "vega_to_svg", lambda spec: "<svg/>")
    assert (
        render.convert(
            render.RenderRequest(grammar="vega", format="svg", specification={})
        )
        == b"<svg/>"
    )
    assert configured["allowed_base_urls"] == []
    assert configured["base_url"] is False
    assert configured["auto_google_fonts"] is False
    assert configured["google_fonts"] == []
    assert configured["vega_plugins"] == []
    assert configured["allow_per_request_plugins"] is False
    assert configured["allow_google_fonts"] is False
    assert configured["max_v8_heap_size_mb"] == 256
    assert configured["max_v8_execution_time_secs"] == 20


def test_real_worker_error_is_structured_without_exposing_specification():
    with pytest.raises(AnalyticsError, match="renderer could not produce") as failure:
        render.render_chart(
            {"marks": [{"type": "private-untrusted-text"}]},
            grammar="vega",
            format="svg",
        )
    assert failure.value.code == "export_failed"
    assert "private-untrusted-text" not in str(failure.value)


def test_export_preserves_callers_renderer_configuration():
    before = render.vl_convert.get_config()
    render.render_chart({"width": 1, "height": 1}, grammar="vega", format="svg")
    assert render.vl_convert.get_config() == before
