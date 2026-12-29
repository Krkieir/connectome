import { useEffect, useRef } from "react";
import type { ApiClient } from "../api/client";
import type { GeminiPaneBounds, GeminiPaneHole, GeminiPaneRequest } from "../api/types";
import { useTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";
import { geminiPaneDecor } from "../utils/geminiDecor";

interface GeminiPaneProps {
  client: ApiClient;
  request: GeminiPaneRequest;
  /** Our row below is a separate capsule, not the lower part of the page's input. */
  rowOnly: boolean;
  light: boolean;
  /** A dialog is open. The page is a native view above all HTML, so it must step aside. */
  covered: boolean;
  /** How many menus are open. They are cut out of the page instead of hiding it. */
  openMenus: number;
  onError: (message: string) => void;
}

// Commands run concurrently on the Rust side; keep "leave" and the next "open" in order.
let queue: Promise<unknown> = Promise.resolve();
function enqueue(task: () => Promise<void>, onError?: (message: string) => void) {
  queue = queue.then(task).catch((err: unknown) => {
    onError?.(err instanceof Error ? err.message : String(err));
  });
}

function measure(el: HTMLElement): GeminiPaneBounds {
  const r = el.getBoundingClientRect();
  const k = window.devicePixelRatio;
  return { x: r.x * k, y: r.y * k, width: r.width * k, height: r.height * k };
}

/** Where open menus lie over the page. */
function menuHoles(pane: HTMLElement): GeminiPaneHole[] {
  const p = pane.getBoundingClientRect();
  const k = window.devicePixelRatio;
  return Array.from(document.querySelectorAll(".ct-popover"), (el) => {
    const r = el.getBoundingClientRect();
    return {
      left: Math.round((r.left - p.left) * k),
      top: Math.round((r.top - p.top) * k),
      right: Math.round((r.right - p.left) * k),
      bottom: Math.round((r.bottom - p.top) * k),
      radius: Math.round(parseFloat(getComputedStyle(el).borderTopLeftRadius) * k) || 0,
    };
  });
}

/** Reserves the space over which the desktop shell places the real Gemini page. */
export function GeminiPane({
  client,
  request,
  rowOnly,
  light,
  covered,
  openMenus,
  onError,
}: GeminiPaneProps) {
  const t = useTranslator(chatDict);
  const ref = useRef<HTMLDivElement>(null);
  const latest = useRef({ light, covered, onError });
  latest.current = { light, covered, onError };

  useEffect(() => {
    enqueue(
      async () => {
        if (!ref.current) return;
        const bounds = measure(ref.current);
        await client.geminiOpen(request, latest.current.light, bounds, geminiPaneDecor());
        if (latest.current.covered) await client.geminiSetCovered(true);
      },
      (message) => latest.current.onError(message),
    );
  }, [client, request]);

  useEffect(() => {
    enqueue(() => client.geminiSetCovered(covered));
  }, [client, covered]);

  useEffect(() => {
    if (openMenus === 0) return;
    const cut = () =>
      enqueue(async () => {
        if (ref.current) await client.geminiSetHoles(menuHoles(ref.current));
      });
    cut();
    // A menu grows a little while it appears.
    document.addEventListener("animationend", cut);
    return () => {
      document.removeEventListener("animationend", cut);
      enqueue(() => client.geminiSetHoles([]));
    };
  }, [client, openMenus]);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const update = () => enqueue(() => client.geminiSetBounds(measure(el)));
    const observer = new ResizeObserver(update);
    observer.observe(el);
    window.addEventListener("resize", update);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", update);
      enqueue(() => client.geminiLeave());
    };
  }, [client]);

  return (
    <div
      ref={ref}
      className={`ct-gemini-pane ${rowOnly ? "ct-over-row" : ""}`}
      aria-label={t("geminiChatAria")}
    />
  );
}
