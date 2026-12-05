import { parseGoto } from "./dates";
import { $ } from "./ui";

export interface GotoDeps {
  /** The date being looked at: bare days and months are read relative to it. */
  viewing: () => Date;
  go: (d: Date) => void;
}

/** The "g" box: type a date, Enter jumps there, Esc closes. */
export function createGoto(deps: GotoDeps): { open: () => void; isOpen: () => boolean } {
  const overlay = $<HTMLDivElement>("goto");
  const form = $<HTMLFormElement>("goto-form");
  const input = $<HTMLInputElement>("goto-input");
  const status = $<HTMLParagraphElement>("goto-status");

  const close = () => {
    input.blur();
    overlay.hidden = true;
  };

  function submit(): void {
    const d = parseGoto(input.value, deps.viewing(), new Date());
    if (!d) {
      status.classList.add("err");
      status.textContent = "Try 2026-12-08, 12-08, 15, +30, -7, today or tomorrow";
      return;
    }
    close();
    deps.go(d);
  }

  form.addEventListener("submit", (e) => e.preventDefault());
  overlay.addEventListener("mousedown", (e) => {
    if (e.target === overlay) close();
    // clicks on the card must not take the focus (and Esc / Enter with it) away from the input
    else if (e.target !== input) e.preventDefault();
  });
  overlay.addEventListener("keydown", (e) => {
    if (e.isComposing || (e.ctrlKey && (e.key === "/" || e.key === "?"))) return; // help is handled globally
    if (e.key === "Escape") close();
    else if (e.key === "Enter") submit();
    else if (e.key !== "Tab") return;
    e.preventDefault();
    e.stopPropagation();
  });

  return {
    isOpen: () => !overlay.hidden,
    open() {
      input.value = "";
      status.textContent = "";
      status.classList.remove("err");
      overlay.hidden = false;
      input.focus();
    },
  };
}
