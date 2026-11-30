import { $ } from "./ui";

export interface SignInDeps {
  signIn: () => Promise<void>;
  /** Stop waiting for the browser. */
  cancel: () => Promise<void>;
  /** Called after a successful sign-in. */
  onDone: () => void;
}

const errText = (e: unknown): string => (e instanceof Error ? e.message : String(e)).replace(/^SIGN_IN: /, "");

/**
 * The "Connect Google Calendar" card: Enter or the button opens the browser to sign in. While
 * waiting, you can open the browser again (say you closed the tab) or cancel.
 */
export function createSignIn(deps: SignInDeps): { open: (message?: string) => void; close: () => void; isOpen: () => boolean } {
  const overlay = $<HTMLDivElement>("signin");
  const msg = $<HTMLParagraphElement>("signin-msg");
  const btn = $<HTMLButtonElement>("signin-btn");
  const status = $<HTMLParagraphElement>("signin-status");
  const cancelBtn = $<HTMLButtonElement>("signin-cancel");
  /** Number of the current attempt; answers from abandoned ones are ignored. */
  let attempt = 0;
  let waiting = false;

  const isOpen = () => !overlay.hidden;

  function setWaiting(on: boolean): void {
    waiting = on;
    btn.textContent = on ? "Open the browser again" : "Sign in with Google";
    cancelBtn.hidden = !on;
  }

  function cancel(): void {
    if (!waiting) return;
    attempt++;
    setWaiting(false);
    status.textContent = "Sign-in cancelled";
    void deps.cancel().catch(() => {});
  }

  /** Close the card, giving up on a sign-in that is still waiting. */
  function close(): void {
    cancel();
    overlay.hidden = true;
  }

  async function start(): Promise<void> {
    const mine = ++attempt;
    setWaiting(true);
    btn.focus();
    status.classList.remove("err");
    status.textContent = "Waiting for you in the browser\u2026";
    try {
      await deps.signIn();
      if (mine !== attempt) return;
      setWaiting(false);
      close();
      deps.onDone();
    } catch (e) {
      if (mine !== attempt) return;
      setWaiting(false);
      status.classList.add("err");
      status.textContent = errText(e);
    }
  }

  function open(message?: string): void {
    msg.textContent = message ? errText(message) : "calibre needs access to your Google Calendar. Your browser will open so you can approve it.";
    status.textContent = "";
    status.classList.remove("err");
    overlay.hidden = false;
    btn.focus();
  }

  btn.addEventListener("click", () => void start());
  cancelBtn.addEventListener("click", () => {
    cancel();
    btn.focus();
  });
  overlay.addEventListener("keydown", (e) => {
    if (e.ctrlKey && (e.key === "/" || e.key === "?")) return;
    if (e.key === "Escape") close();
    else if (e.key === "Enter") {
      if (document.activeElement === cancelBtn) cancelBtn.click();
      else void start();
    }
    else return;
    e.preventDefault();
    e.stopPropagation();
  });

  return { open, close, isOpen };
}
