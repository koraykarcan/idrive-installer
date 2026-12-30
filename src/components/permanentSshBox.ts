import { el, formatError, makeNbtSshPermanent } from "../api";
import { t } from "../i18n";
import type { SshOpenViewState } from "../views/sshOpenView";
import { buildSshParams, noteHostKeyMismatch, renderTofuBanner, type UnitViewState } from "../views/unitView";
import { renderOperationBanner } from "./banners";

/** The unlock file of an NBT opens SSH on this port only. */
const UNLOCK_PORT = 31;

/** Makes the SSH that the unlock file has opened on an NBT stay. Uses the connection of the NBT page. */
export function renderPermanentSshBox(
  state: SshOpenViewState,
  nbt: UnitViewState,
  rerender: () => void
): HTMLElement {
  const box = el("div", {
    className: "list-row",
    attrs: { style: "flex-direction: column; align-items: stretch;" },
  }, [
    el("div", { className: "list-row-title", text: t("permanentTitle") }),
    el("div", { className: "field-hint", text: t("permanentHint") }),
  ]);

  const hostInput = el("input", {
    className: "input input-mono",
    attrs: { type: "text", value: nbt.host, autocomplete: "off" },
  });
  hostInput.addEventListener("input", () => {
    nbt.host = hostInput.value;
    nbt.probeResult = null;
  });
  const passInput = el("input", {
    className: "input",
    attrs: {
      type: "password",
      value: nbt.password,
      placeholder: t("passwordPlaceholder"),
      autocomplete: "off",
    },
  });
  passInput.addEventListener("input", () => {
    nbt.password = passInput.value;
  });
  box.appendChild(
    el("div", { className: "form-grid" }, [
      el("div", { className: "field" }, [el("label", { text: t("hostLabel") }), hostInput]),
      el("div", { className: "field" }, [
        el("label", { text: t("passwordLabel") }),
        passInput,
        el("span", { className: "field-hint", text: t("passwordHintDefault") }),
      ]),
    ])
  );
  const tofuBox = renderTofuBanner(nbt, () => {
    // Only the changed key was in the way.
    if (!nbt.tofuErrorDetail) state.permanentError = null;
    rerender();
  });
  if (tofuBox) box.appendChild(tofuBox);

  const button = el("button", {
    className: "btn btn-primary",
    text: t(state.permanentRunning ? "permanentRunning" : "permanentBtn"),
    attrs: { type: "button" },
  });
  button.disabled = state.permanentRunning;
  button.addEventListener("click", async () => {
    state.permanentRunning = true;
    state.permanentResult = null;
    state.permanentError = null;
    nbt.tofuErrorDetail = null;
    nbt.tofuCandidateKey = null;
    rerender();
    try {
      const result = await makeNbtSshPermanent({ ...buildSshParams(nbt), port: UNLOCK_PORT });
      state.permanentResult = result;
      if (!nbt.expectedHostKey.trim() && result.host_key_fingerprint) {
        nbt.expectedHostKey = result.host_key_fingerprint;
      }
    } catch (err) {
      state.permanentError = formatError(err);
      noteHostKeyMismatch(nbt, state.permanentError);
    } finally {
      state.permanentRunning = false;
      rerender();
    }
  });
  box.appendChild(el("div", { className: "btn-row" }, [button]));
  const banner = renderOperationBanner(state.permanentResult, state.permanentError);
  if (banner) box.appendChild(banner);
  return box;
}
