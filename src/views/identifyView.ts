import {
  clearEl,
  discoverUnits,
  el,
  formatError,
  identifyUnit,
  type DiscoveredUnit,
  type Discovery,
  type UnitFamily,
  type UnitProbeResult,
} from "../api";
import { backendText } from "../backendText";
import { t } from "../i18n";
import {
  CONNECTION_HELP,
  identifyFromText,
  MAP_FAMILIES,
  PORT_TEXT,
  type FinderResult,
  type UnsupportedUnit,
} from "../unitFinder";

/** Connection details carried to the unit's own page, so nothing is typed twice. */
export interface UnitConnection {
  host: string;
  port: number;
  user: string;
  password: string;
  hostKey: string;
  gatewayIp: string | null;
  probe: UnitProbeResult;
}

export interface IdentifyViewState {
  versionText: string;
  pickedMapWord: string | null;

  host: string;
  port: number;
  password: string;
  gatewayIp: string | null;
  busy: "scan" | "identify" | null;
  /** What the last scan has shown. */
  discovery: Discovery | null;
  error: string | null;
  connection: UnitConnection | null;
  probe: UnitProbeResult | null;
}

export interface IdentifyViewProps {
  onOpenUnit: (unit: UnitFamily, connection?: UnitConnection) => void;
  onOpenSshHelp: () => void;
  onOpenGuide: () => void;
  /** Fingerprint already trusted for this address, so a changed key is still caught. */
  knownHostKey: (host: string) => string | null;
}

export function createIdentifyViewState(): IdentifyViewState {
  return {
    versionText: "",
    pickedMapWord: null,
    host: "",
    port: 22,
    password: "",
    gatewayIp: null,
    busy: null,
    discovery: null,
    error: null,
    connection: null,
    probe: null,
  };
}

/** The found addresses on which SSH answers. */
function withSsh(discovery: Discovery | null): DiscoveredUnit[] {
  return discovery?.units.filter((u) => u.ssh_ports_open.length > 0) ?? [];
}

/** What each SSH port of a found address does. */
export function portsText(unit: DiscoveredUnit): string {
  return unit.ports.map((p) => `Port ${p.port}: ${t(PORT_TEXT[p.state])}`).join(" • ");
}

export function unitDisplayName(unit: UnitFamily): string {
  switch (unit) {
    case "entrynav2":
      return "EntryNav2";
    case "nbt":
      return "NBT";
    case "nbtevo":
      return "NBT EVO";
    case "nbtevo_id4":
      return "NBT EVO iDrive 4";
    case "cic":
      return "CIC HIGH";
  }
}

export function openPageLabel(unit: UnitFamily): string {
  return t("identifyOpenPage").replace("{unit}", unitDisplayName(unit));
}

function unsupportedText(unit: UnsupportedUnit): string {
  switch (unit) {
    case "entrynav":
      return t("identifyUnsupportedEntrynav");
    case "champ2":
      return t("identifyUnsupportedChamp2");
    case "ccc":
      return t("identifyUnsupportedCcc");
    case "mgu":
      return t("identifyUnsupportedMgu");
  }
}

function button(text: string, className: string, onClick: () => void): HTMLButtonElement {
  const btn = el("button", { className, text, attrs: { type: "button" } });
  btn.addEventListener("click", onClick);
  return btn;
}

function supportedBanner(
  unit: UnitFamily,
  hint: string,
  open: () => void,
  other?: HTMLElement
): HTMLElement {
  return el("div", { className: "banner banner-success" }, [
    el("div", { className: "banner-title", text: `${t("identifyYourUnit")} ${unitDisplayName(unit)}` }),
    el("div", { text: hint }),
    el("div", { className: "btn-row banner-actions" }, [
      button(openPageLabel(unit), "btn btn-primary btn-sm", open),
      other ?? null,
    ]),
  ]);
}

function finderBanner(result: FinderResult, props: IdentifyViewProps): HTMLElement {
  switch (result.kind) {
    case "supported":
      return supportedBanner(
        result.unit,
        result.unit === "cic"
          ? t("identifyCicHint")
          : t(result.unit === "nbtevo" ? "identifyEvoHint" : "identifyMapHint"),
        () => props.onOpenUnit(result.unit),
        // The map's name does not tell which iDrive an NBT EVO has.
        result.unit === "nbtevo"
          ? button(openPageLabel("nbtevo_id4"), "btn btn-sm", () => props.onOpenUnit("nbtevo_id4"))
          : undefined
      );
    case "unsupported":
      return el("div", { className: "banner banner-danger" }, [
        el("div", { className: "banner-title", text: t("identifyUnsupportedTitle") }),
        el("div", { text: unsupportedText(result.unit) }),
      ]);
    case "ambiguous":
      return el("div", { className: "banner banner-warn", text: t("identifyAmbiguous") });
    case "none":
      return el("div", { className: "banner banner-warn", text: t("identifyNoMatch") });
  }
}

export function renderIdentifyView(
  container: HTMLElement,
  state: IdentifyViewState,
  props: IdentifyViewProps,
  rerender: () => void
): void {
  clearEl(container);
  const root = el("div", { className: "view-container" });

  root.appendChild(
    el("div", { className: "view-header" }, [
      el("div", { className: "view-title-group" }, [
        el("h1", { text: t("identifyTitle") }),
        el("p", { text: t("identifyDesc") }),
      ]),
    ])
  );

  root.appendChild(
    el("div", { className: "banner banner-info" }, [
      el("div", { className: "banner-title", text: t("guideFirstTitle") }),
      el("div", { text: t("guideFirstBody") }),
      el("div", { className: "btn-row banner-actions" }, [
        button(t("guideOpen"), "btn btn-primary btn-sm", props.onOpenGuide),
      ]),
    ])
  );
  root.appendChild(renderMapCard(state, props));
  root.appendChild(renderCableCard(state, props, rerender));

  root.appendChild(
    el("section", { className: "card" }, [
      el("h2", { className: "card-title", text: t("identifyNoNavTitle") }),
      el("p", { className: "card-subtitle", text: t("identifyNoNavBody") }),
      el("ul", { className: "plain-list" }, [
        el("li", { text: t("identifyCode609") }),
        el("li", { text: t("identifyCode606") }),
        el("li", { text: t("identifyCode6u3") }),
      ]),
    ])
  );

  container.appendChild(root);
}

// --- Method 1: the map's name, no cable needed ---

function renderMapCard(state: IdentifyViewState, props: IdentifyViewProps): HTMLElement {
  const card = el("section", { className: "card" }, [
    el("div", {}, [
      el("h2", { className: "card-title", text: t("identifyMapTitle") }),
      el("p", { className: "card-subtitle", text: t("identifyMapSubtitle") }),
    ]),
    el("ol", { className: "plain-list" }, [
      el("li", { text: t("identifyMapStep1") }),
      el("li", { text: t("identifyMapStep2") }),
      el("li", { text: t("identifyMapStep3") }),
    ]),
  ]);

  const input = el("input", {
    className: "input",
    id: "identify-version-text",
    attrs: {
      type: "text",
      value: state.versionText,
      placeholder: t("identifyTextPlaceholder"),
      autocomplete: "off",
      spellcheck: "false",
    },
  });
  card.appendChild(
    el("div", { className: "field" }, [
      el("label", { text: t("identifyTextLabel"), attrs: { for: "identify-version-text" } }),
      input,
    ])
  );

  const grid = el("div", { className: "map-grid" });
  const tiles = MAP_FAMILIES.map((family) => {
    const tile = el("button", { className: "pkg-tab", attrs: { type: "button" } }, [
      el("span", { className: "pkg-tab-name", text: family.mapWord }),
      el("span", { className: "pkg-tab-meta", text: family.unitName }),
      el("span", { className: "pkg-tab-meta", text: family.years }),
    ]);
    tile.addEventListener("click", () => {
      state.pickedMapWord = family.mapWord;
      state.versionText = "";
      input.value = "";
      refresh();
    });
    grid.appendChild(tile);
    return { tile, family };
  });
  card.appendChild(grid);

  const resultBox = el("div", { attrs: { role: "status", "aria-live": "polite" } });
  card.appendChild(resultBox);

  // Updated in place: a full rerender on every key press would take the focus from the input.
  const refresh = (): void => {
    const typed = state.versionText.trim();
    const picked = MAP_FAMILIES.find((f) => f.mapWord === state.pickedMapWord);
    const result = typed ? identifyFromText(typed) : (picked?.match ?? null);

    for (const { tile, family } of tiles) {
      const active =
        result !== null &&
        "unit" in result &&
        result.kind === family.match.kind &&
        result.unit === family.match.unit;
      tile.classList.toggle("active", active);
      tile.setAttribute("aria-pressed", String(active));
    }
    clearEl(resultBox);
    if (result) resultBox.appendChild(finderBanner(result, props));
  };

  input.addEventListener("input", () => {
    state.versionText = input.value;
    state.pickedMapWord = null;
    refresh();
  });
  refresh();
  return card;
}

// --- Method 2: ask the head unit itself over the ENET cable ---

function renderCableCard(
  state: IdentifyViewState,
  props: IdentifyViewProps,
  rerender: () => void
): HTMLElement {
  const identify = async (host: string, port: number): Promise<void> => {
    state.host = host;
    state.port = port;
    state.busy = "identify";
    state.error = null;
    state.probe = null;
    state.connection = null;
    rerender();
    const { password, gatewayIp } = state;
    try {
      const probe = await identifyUnit({
        host,
        port,
        user: "root",
        password,
        expected_host_key: props.knownHostKey(host),
      });
      state.probe = probe;
      state.connection = {
        host,
        port,
        user: "root",
        password,
        hostKey: probe.host_key_fingerprint,
        gatewayIp,
        probe,
      };
    } catch (err) {
      state.error = formatError(err);
    } finally {
      state.busy = null;
      rerender();
    }
  };

  const scan = async (): Promise<void> => {
    state.busy = "scan";
    state.error = null;
    state.probe = null;
    state.connection = null;
    state.discovery = null;
    rerender();
    try {
      state.discovery = await discoverUnits();
    } catch (err) {
      state.error = formatError(err);
    } finally {
      state.busy = null;
    }
    // Only with a single candidate is it clear which device should be sent the password.
    const reachable = withSsh(state.discovery);
    if (!state.error && reachable.length === 1) {
      state.gatewayIp = reachable[0].gateway_ip;
      await identify(reachable[0].ip, reachable[0].ssh_ports_open[0]);
    } else {
      rerender();
    }
  };

  const scanBtn = button(
    state.busy === "scan"
      ? t("discovering")
      : state.busy === "identify"
        ? t("identifying")
        : t("identifyScanBtn"),
    "btn btn-primary btn-sm",
    () => void scan()
  );
  scanBtn.disabled = state.busy !== null;

  const card = el("section", { className: "card" }, [
    el("div", { className: "card-header" }, [
      el("div", { className: "card-heading" }, [
        el("h2", { className: "card-title", text: t("identifyCableTitle") }),
        el("p", { className: "card-subtitle", text: t("identifyCableSubtitle") }),
      ]),
      scanBtn,
    ]),
  ]);

  const hostInput = el("input", {
    className: "input input-mono",
    id: "identify-host",
    attrs: {
      type: "text",
      value: state.host,
      placeholder: t("identifyHostPlaceholder"),
      autocomplete: "off",
    },
  });
  const portInput = el("input", {
    className: "input input-mono",
    id: "identify-port",
    attrs: { type: "number", min: "1", max: "65535", value: String(state.port) },
  });
  const passInput = el("input", {
    className: "input",
    id: "identify-password",
    attrs: {
      type: "password",
      value: state.password,
      placeholder: t("passwordPlaceholder"),
      autocomplete: "off",
    },
  });
  const manualBtn = button(t("identifyManualBtn"), "btn btn-sm", () => {
    state.gatewayIp = null;
    void identify(state.host.trim(), state.port);
  });
  const updateManualBtn = (): void => {
    manualBtn.disabled = state.busy !== null || !state.host.trim();
  };
  updateManualBtn();

  hostInput.addEventListener("input", () => {
    state.host = hostInput.value;
    updateManualBtn();
  });
  portInput.addEventListener("input", () => {
    const port = Number.parseInt(portInput.value, 10);
    if (port > 0 && port <= 65535) state.port = port;
  });
  passInput.addEventListener("input", () => {
    state.password = passInput.value;
  });

  card.appendChild(
    el("div", { className: "form-grid-3" }, [
      el("div", { className: "field" }, [
        el("label", { text: t("passwordLabel"), attrs: { for: "identify-password" } }),
        passInput,
      ]),
      el("div", { className: "field" }, [
        el("label", { text: t("identifyHostLabel"), attrs: { for: "identify-host" } }),
        hostInput,
      ]),
      el("div", { className: "field" }, [
        el("label", { text: t("portLabel"), attrs: { for: "identify-port" } }),
        el("div", { className: "input-row" }, [portInput, manualBtn]),
      ]),
    ])
  );

  const reachable = withSsh(state.discovery);
  const help = state.discovery && CONNECTION_HELP[state.discovery.state];

  if (state.discovery && help && state.busy === null && !state.probe) {
    const { units } = state.discovery;
    card.appendChild(
      el("div", { className: "banner banner-warn" }, [
        el("div", { text: t(help) }),
        ...units.map((u) => el("div", { className: "mono", text: `${u.ip} (${u.source}) • ${portsText(u)}` })),
        el("div", { text: t("identifyUseMapName") }),
        units.length > 0
          ? el("div", { className: "btn-row banner-actions" }, [
              button(t("sshOpenTitle"), "btn btn-sm", props.onOpenSshHelp),
            ])
          : null,
      ])
    );
  }

  if (reachable.length > 1) {
    const list = el("div", { className: "item-list" });
    for (const c of reachable) {
      const pick = button(t("identifyManualBtn"), "btn btn-sm", () => {
        state.gatewayIp = c.gateway_ip;
        void identify(c.ip, c.ssh_ports_open[0]);
      });
      pick.disabled = state.busy !== null;
      list.appendChild(
        el("div", { className: "list-row" }, [
          el("div", { className: "list-row-main" }, [
            el("div", { className: "list-row-title mono", text: c.ip }),
            el("div", {
              className: "list-row-meta",
              text: `${c.source} • SSH: ${c.ssh_ports_open.join(", ")}`,
            }),
          ]),
          pick,
        ])
      );
    }
    card.appendChild(el("div", { className: "field-hint", text: t("identifyPickOne") }));
    card.appendChild(list);
  }

  if (state.error) {
    card.appendChild(
      el("div", { className: "banner banner-danger", text: backendText(state.error) })
    );
  }

  const { probe, connection } = state;
  if (probe?.detected_unit && connection) {
    const unit = probe.detected_unit;
    card.appendChild(
      supportedBanner(unit, `${t("identifyConfirmed")} ${probe.os_info}`, () =>
        props.onOpenUnit(unit, connection)
      )
    );
  } else if (probe) {
    card.appendChild(
      el("div", { className: "banner banner-danger" }, [
        el("div", { className: "banner-title", text: t("identifyUnsupportedTitle") }),
        el("div", { text: `${t("identifyUnknownSystem")} ${probe.os_info}` }),
        ...probe.warnings.map((w) => el("div", { text: backendText(w) })),
      ])
    );
  }
  return card;
}
