// aura-webclap device-panel kit (openDAW pattern). Plain script → `AuraPanel`.
// Frames: POLL/BEGIN/SET/END/HOVER. Gestures: hover + vertical drag; no dblclick/
// contextmenu/wheel; no preventDefault on press; setPointerCapture OK.
// Kinds: "plain" f64 low..high; "int" whole; "range" 0..1; "steps" labels[low..high];
// "bool" → steps 0..1 labels Off/On.
// Layout keys: large, knobs, stack, readouts, choices (choiceRow), labels (row, null=gap),
// meters (POLL bar, no SET).
"use strict";
var AuraPanel = (() => {
  const PAGE_POLL = 1;
  const PAGE_PARAM_BEGIN = 2;
  const PAGE_PARAM_SET = 3;
  const PAGE_PARAM_END = 4;
  const PAGE_HOVER = 7;
  const PLUGIN_STATUS = 1;
  const HOVER_NONE = 0xffffffff;
  const SIZES = { L: 44, M: 28, S: 20 };
  const START = -135;
  const SWEEP = 270;
  const SVG_NS = "http://www.w3.org/2000/svg";
  const POLL_MS = 33;
  const ECHO_MS = 400;

  const clamp = (value, low, high) => Math.min(high, Math.max(low, value));

  const svg = (name, attrs = {}, parent) => {
    const el = document.createElementNS(SVG_NS, name);
    for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
    parent?.append(el);
    return el;
  };

  const polar = (cx, cy, radius, degrees) => {
    const rad = (degrees * Math.PI) / 180;
    return [cx + radius * Math.sin(rad), cy - radius * Math.cos(rad)];
  };

  const arcPath = (cx, cy, radius, from, to) => {
    if (Math.abs(to - from) < 0.01) return "";
    const a0 = Math.min(from, to);
    const a1 = Math.max(from, to);
    const [x0, y0] = polar(cx, cy, radius, a0);
    const [x1, y1] = polar(cx, cy, radius, a1);
    const large = Math.abs(a1 - a0) > 180 ? 1 : 0;
    return `M${x0.toFixed(2)} ${y0.toFixed(2)}A${radius} ${radius} 0 ${large} 1 ${x1.toFixed(2)} ${y1.toFixed(2)}`;
  };

  const knobView = (size, bipolar) => {
    const c = size / 2;
    const ring = c - 0.75;
    const cap = c - 4;
    const root = svg("svg", {
      class: "knob",
      width: size,
      height: size,
      viewBox: `0 0 ${size} ${size}`,
    });
    svg(
      "path",
      {
        d: arcPath(c, c, ring, START, START + SWEEP),
        fill: "none",
        stroke: "var(--track)",
        "stroke-opacity": "0.14",
        "stroke-width": "1.5",
      },
      root,
    );
    const value = svg(
      "path",
      { fill: "none", stroke: "var(--label)", "stroke-width": "1.5" },
      root,
    );
    svg("circle", { cx: c, cy: c, r: cap, fill: "var(--knob)" }, root);
    const pointer = svg(
      "line",
      {
        x1: c,
        y1: c - cap * 0.35,
        x2: c,
        y2: c - cap + 1.25,
        stroke: "var(--label)",
        "stroke-width": "1.25",
        "stroke-linecap": "round",
      },
      root,
    );
    return {
      element: root,
      update: (unit) => {
        const angle = START + unit * SWEEP;
        value.setAttribute(
          "d",
          bipolar ? arcPath(c, c, ring, 0, angle) : arcPath(c, c, ring, START, angle),
        );
        pointer.setAttribute("transform", `rotate(${angle} ${c} ${c})`);
      },
    };
  };

  /** Page → plugin host (postMessage ArrayBuffer). */
  const pluginHost = (post = (bytes) => window.parent.postMessage(bytes, "*")) => {
    const send = (type, id, value) => {
      const view = new DataView(new ArrayBuffer(type === PAGE_PARAM_SET ? 16 : 8));
      view.setUint8(0, type);
      view.setUint32(4, id, true);
      if (type === PAGE_PARAM_SET) view.setFloat64(8, value, true);
      post(view.buffer);
    };
    let hovered = HOVER_NONE;
    let dragging = 0;
    return {
      set: (id, value) => send(PAGE_PARAM_SET, id, value),
      begin: (id) => {
        dragging++;
        send(PAGE_PARAM_BEGIN, id);
      },
      end: (id) => {
        dragging = Math.max(0, dragging - 1);
        send(PAGE_PARAM_END, id);
      },
      hover: (id) => {
        const next = id == null ? HOVER_NONE : id;
        if (next === hovered || (next === HOVER_NONE && dragging > 0)) return;
        hovered = next;
        send(PAGE_HOVER, next);
      },
      poll: () => post(new Uint8Array([PAGE_POLL]).buffer),
    };
  };

  const unitOf = (p, value) => {
    if (p.kind === "range") return value;
    const span = p.high - p.low;
    if (span === 0) return 0;
    return (value - p.low) / span;
  };

  const valueOf = (p, unit) => {
    const u = clamp(unit, 0, 1);
    if (p.kind === "range") return u;
    const raw = p.low + u * (p.high - p.low);
    if (p.kind === "int" || p.kind === "steps") return Math.round(raw);
    return raw;
  };

  const defaultText = (p, value) => {
    if (typeof p.format === "function") return p.format(value);
    if (p.kind === "steps" && Array.isArray(p.labels)) {
      const i = Math.round(value - p.low);
      if (i >= 0 && i < p.labels.length) return p.labels[i];
    }
    const unit = p.unit ?? "";
    if (p.kind === "int" || p.kind === "steps") return `${Math.round(value)}${unit}`;
    const n = Math.abs(value) >= 10 ? value.toFixed(1) : value.toFixed(2);
    return `${n}${unit}`;
  };

  /**
   * Controls context: { param(key), get(key), set(key,v), text(key,v), host }.
   * Kinds: "range" 0..1; "plain" continuous low..high; "int" whole; "steps" discrete.
   */
  const controls = (context) => {
    const { param, get, set, text, host } = context;
    const views = [];
    const dragging = new Set();
    const update = () => views.forEach((v) => v());

    const step = (key, value) => {
      const p = param(key);
      const v = clamp(Math.round(value), p.low, p.high);
      host.begin(p.id);
      set(key, v);
      host.end(p.id);
    };

    const draggable = (element, key, onStep) => {
      const p = param(key);
      let drag = null;
      element.addEventListener("pointerdown", () => host.hover(p.id), { capture: true });
      element.addEventListener("pointerdown", (event) => {
        if (event.button !== 0 || event.ctrlKey || drag !== null) return;
        if (p.kind === "steps") {
          onStep?.();
          return;
        }
        element.setPointerCapture(event.pointerId);
        drag = { pointerId: event.pointerId, unit: unitOf(p, get(key)) };
        element.classList.add("active");
        dragging.add(key);
        host.begin(p.id);
      });
      element.addEventListener("pointermove", (event) => {
        host.hover(p.id);
        if (drag === null || event.pointerId !== drag.pointerId) return;
        const fine = event.altKey || event.shiftKey ? 0.2 : 1.2;
        drag.unit = clamp(drag.unit - (event.movementY / 128) * fine, 0, 1);
        const value = valueOf(p, drag.unit);
        if (value !== get(key)) set(key, value);
      });
      const end = () => {
        if (drag === null) return;
        drag = null;
        element.classList.remove("active");
        dragging.delete(key);
        host.end(p.id);
      };
      element.addEventListener("pointerup", end);
      element.addEventListener("lostpointercapture", end);
      element.addEventListener("pointerenter", () => {
        host.hover(p.id);
        element.classList.add("active");
      });
      element.addEventListener("pointerleave", () => {
        if (drag === null) {
          element.classList.remove("active");
          host.hover(null);
        }
      });
    };

    const knob = (key, size = SIZES.M) => {
      const p = param(key);
      const element = document.createElement("div");
      element.className = "control";
      const view = knobView(size, p.bipolar === true);
      const label = Object.assign(document.createElement("div"), {
        className: "label",
        textContent: p.label ?? "",
      });
      const readout = Object.assign(document.createElement("div"), { className: "readout" });
      element.append(view.element, label, readout);
      views.push(() => {
        view.update(clamp(unitOf(p, get(key)), 0, 1));
        readout.textContent = text(key, get(key));
      });
      draggable(element, key);
      return element;
    };

    const choice = (key) => {
      const p = param(key);
      const labels = p.labels ?? [];
      const element = document.createElement("div");
      element.className = "choice";
      const pillsBox = Object.assign(document.createElement("div"), { className: "pills" });
      element.append(pillsBox);
      if (p.label) {
        element.append(Object.assign(document.createElement("div"), { className: "label", textContent: p.label }));
      }
      const pills = labels.map((label, index) => {
        const pill = Object.assign(document.createElement("span"), { textContent: label });
        pill.addEventListener("pointerdown", (event) => {
          if (event.button === 0 && !event.ctrlKey) step(key, p.low + index);
        });
        pillsBox.append(pill);
        return pill;
      });
      element.addEventListener("pointerdown", () => host.hover(p.id), { capture: true });
      element.addEventListener("pointermove", () => host.hover(p.id));
      element.addEventListener("pointerleave", () => host.hover(null));
      views.push(() =>
        pills.forEach((pill, index) =>
          pill.classList.toggle("on", index === Math.round(get(key) - p.low)),
        ),
      );
      return element;
    };

    const choiceRow = (key) => {
      const p = param(key);
      const labels = p.labels ?? [];
      const element = document.createElement("div");
      element.className = "parameter steps";
      const name = Object.assign(document.createElement("span"), { className: "name", textContent: p.label ?? "" });
      const pillsBox = Object.assign(document.createElement("span"), { className: "pills" });
      element.append(name, pillsBox);
      const pills = labels.map((label, index) => {
        const pill = Object.assign(document.createElement("span"), { textContent: label });
        pill.addEventListener("pointerdown", (event) => {
          if (event.button === 0 && !event.ctrlKey) step(key, p.low + index);
        });
        pillsBox.append(pill);
        return pill;
      });
      element.addEventListener("pointerdown", () => host.hover(p.id), { capture: true });
      element.addEventListener("pointermove", () => host.hover(p.id));
      element.addEventListener("pointerleave", () => host.hover(null));
      views.push(() =>
        pills.forEach((pill, index) =>
          pill.classList.toggle("on", index === Math.round(get(key) - p.low)),
        ),
      );
      return element;
    };

    const row = (key) => {
      const p = param(key);
      const element = document.createElement("div");
      element.className = p.kind === "steps" ? "parameter steps" : "parameter";
      const name = Object.assign(document.createElement("span"), { className: "name", textContent: p.label ?? "" });
      const valueEl = Object.assign(document.createElement("span"), { className: "value" });
      element.append(name, valueEl);
      views.push(() => {
        valueEl.textContent = text(key, get(key));
      });
      draggable(element, key, () => {
        const cur = Math.round(get(key));
        step(key, cur >= p.high ? p.low : cur + 1);
      });
      return element;
    };

    /** POLL-only level bar. `get(key)` is 0..1 (DSP dB-mapped). No SET. */
    const meter = (key) => {
      const p = param(key);
      const element = document.createElement("div");
      element.className = "meter";
      const track = Object.assign(document.createElement("div"), { className: "track" });
      const fill = Object.assign(document.createElement("div"), { className: "fill" });
      track.append(fill);
      const label = Object.assign(document.createElement("div"), {
        className: "label",
        textContent: p.label ?? "",
      });
      element.append(track, label);
      views.push(() => {
        fill.style.height = `${clamp(get(key), 0, 1) * 100}%`;
      });
      return element;
    };

    const control = (key, size) => {
      const p = param(key);
      return p.kind === "steps" ? choice(key) : knob(key, size);
    };

    /** POLL/status text only — no BEGIN/SET/END, no hover. */
    const statusReadout = (key) => {
      const p = param(key);
      const element = document.createElement("div");
      element.className = "control readout-only";
      const label = Object.assign(document.createElement("div"), {
        className: "label",
        textContent: p.label ?? "",
      });
      const value = Object.assign(document.createElement("div"), { className: "value" });
      element.append(label, value);
      views.push(() => {
        value.textContent = text(key, get(key));
      });
      return element;
    };

    const layout = (columns, group) => {
      for (const column of columns) {
        const cells = document.createElement("div");
        if (column.large !== undefined) {
          cells.className = "column large";
          cells.append(control(column.large, SIZES.L));
        } else if (column.knobs !== undefined) {
          cells.className = `column rows-${column.rows ?? 3}`;
          for (const cell of column.knobs) {
            const slot = Object.assign(document.createElement("div"), { className: "cell" });
            if (cell !== null) slot.append(knob(cell[0], SIZES[cell[1]] ?? SIZES.M));
            cells.append(slot);
          }
        } else if (column.stack !== undefined) {
          cells.className = "column stack";
          for (const [key, size] of column.stack) {
            cells.append(control(key, SIZES[size] ?? SIZES.M));
          }
        } else if (column.readouts !== undefined) {
          cells.className = "column readouts";
          for (const key of column.readouts) {
            cells.append(statusReadout(key));
          }
        } else if (column.choices !== undefined) {
          cells.className = "column labels choices";
          for (const key of column.choices) cells.append(choiceRow(key));
        } else if (column.labels !== undefined) {
          cells.className = "column labels";
          for (const key of column.labels) {
            cells.append(
              key === null
                ? Object.assign(document.createElement("div"), { className: "gap" })
                : row(key),
            );
          }
        } else if (column.meters !== undefined) {
          cells.className = "column meters";
          for (const key of column.meters) cells.append(meter(key));
        }
        group.append(cells);
      }
    };

    return { knob, choice, choiceRow, row, meter, layout, update, dragging };
  };

  /** Parse PLUGIN_STATUS: u8 type, u8 count, count×(u32 id LE + f64 plain LE). */
  const parseStatus = (buffer) => {
    if (!(buffer instanceof ArrayBuffer) || buffer.byteLength < 2) return null;
    const view = new DataView(buffer);
    if (view.getUint8(0) !== PLUGIN_STATUS) return null;
    const count = view.getUint8(1);
    const need = 2 + count * 12;
    if (view.byteLength < need) return null;
    const values = new Map();
    for (let i = 0; i < count; i++) {
      const at = 2 + i * 12;
      values.set(view.getUint32(at, true), view.getFloat64(at + 4, true));
    }
    return values;
  };

  /**
   * Mount a device panel card.
   * spec: { width, params: {key: {id,label,kind,low,high,bipolar?,unit?,format?}}, layout }
   */
  const mount = (spec) => {
    const host = pluginHost();
    const params = new Map(
      Object.entries(spec.params).map(([key, p]) => [
        key,
        (() => {
          const base = { kind: "plain", low: 0, high: 1, bipolar: false, ...p };
          if (base.kind === "bool") {
            return {
              ...base,
              kind: "steps",
              low: 0,
              high: 1,
              labels: base.labels ?? ["Off", "On"],
            };
          }
          return base;
        })(),
      ]),
    );
    const values = new Map(
      [...params.entries()].map(([key, p]) => [key, p.default ?? (p.low + p.high) / 2]),
    );
    const idToKey = new Map([...params.entries()].map(([key, p]) => [p.id, key]));
    const sent = new Map();

    const ui = controls({
      param: (key) => params.get(key),
      get: (key) => values.get(key),
      set: (key, next) => {
        const p = params.get(key);
        const value = p.kind === "int" || p.kind === "steps" ? Math.round(next) : next;
        if (value === values.get(key)) return;
        values.set(key, value);
        sent.set(p.id, { value, time: performance.now() });
        host.set(p.id, value);
        ui.update();
      },
      text: (key, value) => {
        const p = params.get(key);
        return defaultText(p, value);
      },
      host,
    });

    const stage =
      document.getElementById("stage") ??
      document.body.appendChild(Object.assign(document.createElement("div"), { id: "stage" }));
    const card = document.createElement("div");
    card.className = "card";
    card.style.width = `${spec.width}px`;
    const group = Object.assign(document.createElement("div"), { className: "group" });
    card.append(group);
    stage.append(card);
    ui.layout(spec.layout ?? [{ large: Object.keys(spec.params)[0] }], group);
    ui.update();

    const zoomToWindow = () => {
      const zoom = Math.max(0.25, Math.min(innerWidth / spec.width, innerHeight / 176));
      stage.style.transform = `scale(${zoom})`;
      stage.style.transformOrigin = "top left";
    };
    addEventListener("resize", zoomToWindow);
    zoomToWindow();

    addEventListener("message", (event) => {
      const parsed = parseStatus(event.data);
      if (parsed === null) return;
      const now = performance.now();
      let changed = false;
      for (const [id, value] of parsed) {
        const key = idToKey.get(id);
        if (key === undefined) continue;
        if (ui.dragging.has(key)) continue;
        const mine = sent.get(id);
        if (mine !== undefined) {
          if (value !== mine.value && now - mine.time < ECHO_MS) continue;
          sent.delete(id);
        }
        if (value !== values.get(key)) {
          values.set(key, value);
          changed = true;
        }
      }
      if (changed) ui.update();
    });

    let lastPoll = 0;
    const frame = (now) => {
      if (now - lastPoll >= POLL_MS) {
        lastPoll = now;
        host.poll();
      }
      requestAnimationFrame(frame);
    };
    document.fonts.ready.then(() => requestAnimationFrame(frame));

    return { host, values, update: ui.update };
  };

  return {
    PAGE_POLL,
    PAGE_PARAM_BEGIN,
    PAGE_PARAM_SET,
    PAGE_PARAM_END,
    PAGE_HOVER,
    PLUGIN_STATUS,
    HOVER_NONE,
    SIZES,
    clamp,
    pluginHost,
    controls,
    parseStatus,
    mount,
  };
})();
