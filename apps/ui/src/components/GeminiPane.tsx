import { useEffect, useRef } from "react";
import type { ApiClient } from "../api/client";
import type { GeminiPaneBounds, GeminiPaneRequest } from "../api/types";
import { geminiPaneDecor } from "../utils/geminiDecor";
import { BrainField } from "./BrainField";

interface GeminiPaneProps {
  client: ApiClient;
  request: GeminiPaneRequest;
  light: boolean;
  /** A dialog or menu is open. The page is a native view above all HTML, so it must step aside. */
  covered: boolean;
  onError: (message: string) => void;
}

const NO_CHATS: [] = [];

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

/** Reserves the space over which the desktop shell places the real Gemini page. */
export function GeminiPane({ client, request, light, covered, onError }: GeminiPaneProps) {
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
    <div ref={ref} className="ct-page ct-gemini-pane" aria-label="Чат с Gemini">
      <BrainField chats={NO_CHATS} theme={light ? "light" : "dark"} isSyncing={!covered} />
      {!covered && <p className="ct-gemini-loading">Открываю Gemini…</p>}
    </div>
  );
}
