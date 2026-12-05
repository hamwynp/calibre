import type { EditScope } from "./types";
import { $, el, keyOf } from "./ui";

/**
 * The "Delete this event?" box. For a repeating event it also asks which part to delete.
 * j/k pick, Enter deletes (unless Cancel is focused), Esc cancels. Resolves with the chosen scope, or null when cancelled.
 */
export function createConfirm(): {
  askDelete: (title: string, recurring: boolean) => Promise<EditScope | null>;
  askMove: (title: string) => Promise<EditScope | null>;
  isOpen: () => boolean;
} {
  const overlay = $<HTMLDivElement>("confirm");
  const heading = $<HTMLElement>("confirm-title");
  const msg = $<HTMLElement>("confirm-msg");
  const opts = $<HTMLDivElement>("confirm-opts");
  const ok = $<HTMLButtonElement>("confirm-ok");
  const cancel = $<HTMLButtonElement>("confirm-cancel");

  let done: ((v: EditScope | null) => void) | null = null;
  let idx = 0;
  let recurring = false;

  const isOpen = () => !overlay.hidden;

  function finish(v: EditScope | null): void {
    overlay.hidden = true;
    const d = done;
    done = null;
    d?.(v);
  }

  function renderOpts(): void {
    opts.hidden = !recurring;
    opts.replaceChildren(
      ...["This event", "All events in the series"].map((label, i) => {
        const row = el("div", "opt" + (i === idx ? " cur" : ""));
        const text = el("div", "opt-text");
        text.append(el("b", "", label));
        row.append(text);
        row.addEventListener("click", () => {
          idx = i;
          renderOpts();
        });
        return row;
      }),
    );
  }

  const chosen = (): EditScope => (recurring && idx === 1 ? "all" : "one");
  ok.addEventListener("click", () => finish(chosen()));
  cancel.addEventListener("click", () => finish(null));
  overlay.addEventListener("mousedown", (e) => {
    if (e.target === overlay) finish(null);
  });
  overlay.addEventListener("keydown", (e) => {
    if (e.ctrlKey && (e.key === "/" || e.key === "?")) return; // help is handled globally
    const k = keyOf(e);
    if (k === "Escape") finish(null);
    // Enter presses the focused button: on Cancel it must not delete
    else if (e.key === "Enter") finish(document.activeElement === cancel ? null : chosen());
    else if (recurring && (k === "j" || k === "ArrowDown")) (idx = 1), renderOpts();
    else if (recurring && (k === "k" || k === "ArrowUp")) (idx = 0), renderOpts();
    else if (e.key === "Tab") {
      // keep focus inside the box: toggle between the two buttons
      (document.activeElement === ok ? cancel : ok).focus();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  });

  function ask(head: string, text: string, isRecurring: boolean, okLabel: string, danger: boolean): Promise<EditScope | null> {
    finish(null); // never leave an earlier question hanging
    recurring = isRecurring;
    idx = 0;
    heading.textContent = head;
    msg.textContent = text;
    ok.replaceChildren(okLabel + " ", Object.assign(document.createElement("kbd"), { textContent: "Enter" }));
    ok.classList.toggle("danger", danger);
    ok.classList.toggle("primary", !danger);
    renderOpts();
    overlay.hidden = false;
    overlay.focus();
    return new Promise((resolve) => {
      done = resolve;
    });
  }

  return {
    isOpen,
    askDelete: (title, isRecurring) =>
      ask("Delete event?", isRecurring ? `"${title}" is part of a repeating series.` : `"${title}" will be removed from your calendar.`, isRecurring, "Delete", true),
    askMove: (title) => ask("Change a repeating event?", `"${title}" is part of a repeating series. Change the time of:`, true, "Save", false),
  };
}
