import { useEffect, useRef, useState } from "react";
import { createTranslator, getIntlLocale } from "../i18n";
import { coreDict } from "../i18n/locales/core";

const tCore = createTranslator(coreDict);

interface Recognition {
  lang: string;
  interimResults: boolean;
  continuous: boolean;
  onresult: ((ev: { results: ArrayLike<ArrayLike<{ transcript: string }>> }) => void) | null;
  onerror: (() => void) | null;
  onend: (() => void) | null;
  start: () => void;
  stop: () => void;
}

type RecognitionWindow = Window & {
  SpeechRecognition?: new () => Recognition;
  webkitSpeechRecognition?: new () => Recognition;
};

/** Voice input. `onText` gets the text recognised so far, `onEnd` the final one. */
export function useDictation({
  onText,
  onEnd,
  onError,
}: {
  onText?: (text: string) => void;
  onEnd?: (text: string) => void;
  onError: (message: string) => void;
}): { listening: boolean; toggle: () => void } {
  const [listening, setListening] = useState(false);
  const recognition = useRef<Recognition | null>(null);
  const handlers = useRef({ onText, onEnd, onError });
  handlers.current = { onText, onEnd, onError };

  useEffect(
    () => () => {
      const rec = recognition.current;
      if (!rec) return;
      rec.onend = null;
      rec.onresult = null;
      rec.stop();
    },
    [],
  );

  const toggle = () => {
    if (listening) {
      recognition.current?.stop();
      return;
    }
    const w = window as RecognitionWindow;
    const Speech = w.SpeechRecognition ?? w.webkitSpeechRecognition;
    if (!Speech) {
      handlers.current.onError(tCore("dictationUnsupported"));
      return;
    }
    try {
      const rec = new Speech();
      let text = "";
      rec.lang = getIntlLocale();
      rec.interimResults = true;
      rec.continuous = false;
      rec.onresult = (ev) => {
        text = Array.from(ev.results, (r) => r[0]?.transcript ?? "").join("").trim();
        if (text) handlers.current.onText?.(text);
      };
      rec.onerror = () => setListening(false);
      rec.onend = () => {
        setListening(false);
        if (text) handlers.current.onEnd?.(text);
      };
      recognition.current = rec;
      rec.start();
      setListening(true);
    } catch {
      setListening(false);
      handlers.current.onError(tCore("dictationMicError"));
    }
  };

  return { listening, toggle };
}
