import { el, pickFile } from "../api";
import { t } from "../i18n";

export interface FilePickerOptions {
  label: string;
  value: string | null;
  extensions: string[];
  filterName?: string;
  clearable?: boolean;
  onChange: (val: string | null) => void;
}

export function renderFilePickerRow(opts: FilePickerOptions): HTMLElement {
  const browseBtn = el("button", {
    className: "btn",
    text: t("browseBtn"),
    attrs: { type: "button" },
  });
  browseBtn.addEventListener("click", async () => {
    const picked = await pickFile(opts.label, [
      { name: opts.filterName ?? opts.label, extensions: opts.extensions },
    ]);
    if (picked) {
      opts.onChange(picked);
    }
  });

  const controls: Array<Node | null> = [
    el("input", {
      className: "input input-mono",
      attrs: {
        type: "text",
        readonly: "true",
        value: opts.value ?? "",
        placeholder: t("notSelected"),
      },
    }),
    browseBtn,
  ];

  if (opts.clearable) {
    const clearBtn = el("button", {
      className: "btn btn-sm",
      text: t("clearBtn"),
      attrs: { type: "button" },
    });
    clearBtn.disabled = !opts.value;
    clearBtn.addEventListener("click", () => {
      opts.onChange(null);
    });
    controls.push(clearBtn);
  }

  return el("div", { className: "field" }, [
    el("label", { text: opts.label }),
    el("div", { className: "input-row" }, controls),
  ]);
}
