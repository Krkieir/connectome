import {
  Children,
  isValidElement,
  type CSSProperties,
  type KeyboardEvent,
  type OptionHTMLAttributes,
  type ReactElement,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Check, ChevronDown } from "lucide-react";

const GAP = 6;
const EDGE = 10;
const MAX_HEIGHT = 340;
const TYPEAHEAD_RESET_MS = 700;

interface Item {
  value: string;
  label: string;
  hint?: string;
  disabled: boolean;
  /** Set on the first option of an `<optgroup>`. */
  heading?: string;
}

interface SelectProps {
  value: string | number;
  onChange: (value: string) => void;
  /** `<option>` and `<optgroup>`, as in a native select. An option's `title` is shown below it. */
  children: ReactNode;
  className?: string;
  style?: CSSProperties;
  disabled?: boolean;
  title?: string;
  "aria-label"?: string;
}

function textOf(node: ReactNode): string {
  return Children.toArray(node)
    .filter((c) => typeof c === "string" || typeof c === "number")
    .join("");
}

function readItems(children: ReactNode): Item[] {
  return Children.toArray(children).flatMap((child): Item[] => {
    if (!isValidElement(child)) return [];
    if (child.type === "optgroup") {
      const { label, children: inner } = (
        child as ReactElement<{ label: string; children: ReactNode }>
      ).props;
      return readItems(inner).map((item, i) => (i === 0 ? { ...item, heading: label } : item));
    }
    const { props } = child as ReactElement<OptionHTMLAttributes<HTMLOptionElement>>;
    return [
      {
        value: String(props.value ?? ""),
        label: textOf(props.children),
        hint: props.title,
        disabled: Boolean(props.disabled),
      },
    ];
  });
}

/** Drop-in for a native `<select>`, whose list is drawn by the system and ignores the theme. */
export function Select({
  value,
  onChange,
  children,
  className = "",
  style,
  disabled,
  title,
  "aria-label": ariaLabel,
}: SelectProps) {
  const items = readItems(children);
  const current = items.findIndex((i) => i.value === String(value));
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const id = useId();
  const buttonRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const typed = useRef({ text: "", at: 0 });

  const show = () => {
    setActive(Math.max(0, current));
    setOpen(true);
  };
  const choose = (index: number) => {
    const item = items[index];
    if (!item || item.disabled) return;
    setOpen(false);
    if (index !== current) onChange(item.value);
  };

  // The popover lives in the top layer: no dialog or scroll area can clip it.
  useLayoutEffect(() => {
    const button = buttonRef.current;
    const list = listRef.current;
    if (!open || !button || !list) return;
    list.showPopover();
    const r = button.getBoundingClientRect();
    const below = window.innerHeight - r.bottom - GAP - EDGE;
    const above = r.top - GAP - EDGE;
    list.style.minWidth = `${r.width}px`;
    const wanted = Math.min(MAX_HEIGHT, list.scrollHeight + 2);
    const up = wanted > below && above > below;
    list.style.maxHeight = `${Math.min(MAX_HEIGHT, up ? above : below)}px`;
    list.style.top = up ? "auto" : `${r.bottom + GAP}px`;
    list.style.bottom = up ? `${window.innerHeight - r.top + GAP}px` : "auto";
    list.style.left = `${Math.max(EDGE, Math.min(r.left, window.innerWidth - list.offsetWidth - EDGE))}px`;
    list.dataset.up = String(up);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(false);
    const inside = (target: EventTarget | null) =>
      target instanceof Node &&
      (listRef.current?.contains(target) || buttonRef.current?.contains(target));
    const onDown = (e: MouseEvent) => {
      if (!inside(e.target)) close();
    };
    const onScroll = (e: Event) => {
      if (!listRef.current?.contains(e.target as Node)) close();
    };
    document.addEventListener("mousedown", onDown);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", close);
    return () => {
      document.removeEventListener("mousedown", onDown);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", close);
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const list = listRef.current;
    const row = list?.querySelector<HTMLElement>('[data-active="true"]');
    if (!list || !row) return;
    // Not scrollIntoView: it would also scroll the dialog behind, which closes the list.
    const top = row.offsetTop - GAP;
    const bottom = row.offsetTop + row.offsetHeight + GAP;
    if (top < list.scrollTop) list.scrollTop = top;
    else if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight;
  }, [open, active]);

  const move = (from: number, step: 1 | -1) => {
    for (let i = from; i >= 0 && i < items.length; i += step) {
      if (!items[i].disabled) {
        setActive(i);
        return;
      }
    }
  };

  const typeAhead = (key: string) => {
    const now = Date.now();
    const text = (now - typed.current.at > TYPEAHEAD_RESET_MS ? "" : typed.current.text) + key;
    typed.current = { text: text.toLowerCase(), at: now };
    const found = items.findIndex(
      (i) => !i.disabled && i.label.toLowerCase().replace(/^#/, "").startsWith(typed.current.text),
    );
    if (found >= 0) setActive(found);
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (!open) {
      if (!["ArrowDown", "ArrowUp", "Enter", " "].includes(e.key)) return;
      show();
    } else if (e.key === "Tab") {
      setOpen(false);
      return;
    } else if (e.key === "Escape") setOpen(false);
    else if (e.key === "Enter" || (e.key === " " && Date.now() - typed.current.at > TYPEAHEAD_RESET_MS))
      choose(active);
    else if (e.key === "ArrowDown") move(active + 1, 1);
    else if (e.key === "ArrowUp") move(active - 1, -1);
    else if (e.key === "Home") move(0, 1);
    else if (e.key === "End") move(items.length - 1, -1);
    else if (e.key.length === 1) typeAhead(e.key);
    else return;
    // The dialog around must not react to the same key.
    e.preventDefault();
    e.stopPropagation();
  };

  return (
    <>
      <button
        ref={buttonRef}
        type="button"
        role="combobox"
        className={`ct-select ${className} ${open ? "open" : ""}`}
        style={style}
        disabled={disabled}
        title={title}
        aria-label={ariaLabel}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-activedescendant={open ? `${id}-${active}` : undefined}
        onClick={() => (open ? setOpen(false) : show())}
        onKeyDown={onKeyDown}
      >
        <span className="ct-select-value">{items[current]?.label ?? ""}</span>
        <ChevronDown size={14} aria-hidden="true" />
      </button>
      {open && (
        <div
          ref={listRef}
          id={id}
          popover="manual"
          className="ct-popover ct-select-list"
          role="listbox"
          aria-label={ariaLabel ?? title}
          // Keeps focus on the button and stops a surrounding <label> from clicking it again.
          onMouseDown={(e) => e.preventDefault()}
          onClick={(e) => {
            e.preventDefault();
            e.stopPropagation();
          }}
        >
          {items.map((item, i) => (
            <div key={i} role="presentation">
              {item.heading && <div className="ct-menu-label">{item.heading}</div>}
              <div
                id={`${id}-${i}`}
                role="option"
                aria-selected={i === current}
                aria-disabled={item.disabled || undefined}
                data-active={i === active}
                className="ct-select-option"
                onMouseMove={() => i !== active && !item.disabled && setActive(i)}
                onClick={() => choose(i)}
              >
                <span className="ct-menu-item-text">
                  <span>{item.label}</span>
                  {item.hint && <small>{item.hint}</small>}
                </span>
                {i === current && <Check size={15} aria-hidden="true" />}
              </div>
            </div>
          ))}
        </div>
      )}
    </>
  );
}
