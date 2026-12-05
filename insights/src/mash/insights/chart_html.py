"""Self-contained Vega embeds that resize to the available reading width."""

import orjson
from vl_convert import vl_convert

EMBED_SCRIPT = """
const source = JSON.parse(document.getElementById('spec').textContent);
const container = document.getElementById('chart');
let lastWidth = 0;
let currentView;
let rendering = false;
let pending = false;

// Vega shows tooltips on pointer movement. A tap also exposes the selected mark.
container.addEventListener('click', event => {
  const target = event.target;
  if (!(target instanceof Element)) return;
  requestAnimationFrame(() => target.dispatchEvent(new PointerEvent('pointermove', {
    bubbles: true, clientX: event.clientX, clientY: event.clientY, pointerType: 'mouse',
  })));
});

function wrapTitle(title, width) {
  if (title && typeof title === 'object' && typeof title.text === 'string') {
    return {...title, ...wrapTitle(title.text, width)};
  }
  if (typeof title !== 'string') return title;
  const limit = Math.max(16, Math.floor(width / 11));
  const lines = [];
  let line = '';
  for (const word of title.split(/\\s+/)) {
    if (line && line.length + word.length + 1 > limit) {
      lines.push(line);
      line = word;
    } else {
      line = line ? line + ' ' + word : word;
    }
  }
  if (line) lines.push(line);
  return {text: lines, fontSize: width < 500 ? 17 : 20};
}

async function resizeChart() {
  if (rendering) { pending = true; return; }
  const width = Math.floor(container.clientWidth);
  if (width === lastWidth) return;
  lastWidth = width;
  rendering = true;
  try {
    const specification = structuredClone(source);
    const lite = specification.$schema.includes('vega-lite');
    if (lite) {
      specification.padding = 12;
      specification.title = wrapTitle(specification.title, width - 24);
      if (specification.title === undefined) delete specification.title;
      specification.config.legend = {
        ...specification.config.legend,
        columns: width < 500 ? 1 : 2,
        labelLimit: Math.max(100, width - 60),
      };
      specification.config.axis = {
        ...specification.config.axis,
        labelLimit: width < 500 ? 115 : 260,
        titleLimit: Math.max(100, width - 60),
      };
      if (specification.facet) {
        specification.columns = width < 600 ? 1 : 2;
        specification.spec.width = Math.max(120, width / specification.columns - 70);
      } else {
        specification.width = width;
        specification.autosize = {type: 'fit-x', contains: 'padding', resize: true};
      }
    }
    if (currentView) currentView.finalize();
    const embedded = await vegaEmbed(container, specification, {
      actions: false, renderer: 'svg',
    });
    currentView = embedded.view;
  } catch (error) {
    container.textContent = 'The chart could not be displayed.';
    console.error(error);
  } finally {
    rendering = false;
    if (pending) { pending = false; resizeChart(); }
  }
}
new ResizeObserver(resizeChart).observe(container);
resizeChart();
"""


def chart_html(specification: dict) -> str:
    # Specifications contain untrusted history. JSON must remain inert inside
    # the script element, including labels containing literal closing tags.
    serialized = orjson.dumps(specification).decode()
    serialized = (
        serialized.replace("<", "\\u003c")
        .replace(">", "\\u003e")
        .replace("&", "\\u0026")
    )
    bundle = vl_convert.javascript_bundle("window.vegaEmbed = vegaEmbed;").replace(
        "</script", "<\\/script"
    )
    return (
        '<!doctype html><html><head><meta charset="utf-8">'
        '<meta name="viewport" content="width=device-width, initial-scale=1">'
        "<title>Mash Insights</title>"
        "<style>body{margin:0;padding:24px;background:#141311;color:#f3efe6;"
        "font-family:system-ui}#chart{width:100%;max-width:1000px;margin:auto}"
        "#chart .vega-embed{display:block;width:100%;padding:0}"
        "#chart svg{display:block;max-width:100%;height:auto}"
        "@media(max-width:500px){body{padding:12px}}</style></head>"
        '<body><main id="chart" aria-label="Analytical chart"></main>'
        f'<script>{bundle}</script><script type="application/json" id="spec">'
        f"{serialized}</script><script>{EMBED_SCRIPT}</script></body></html>"
    )
