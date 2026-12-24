import { useEffect, useRef, useState, type ReactNode } from "react";
import { Check } from "lucide-react";

interface MenuProps {
  /** Contents of the button that opens the menu. */
  trigger: ReactNode;
  title: string;
  buttonClassName?: string;
  align?: "left" | "right";
  /** Opens upwards, for menus at the bottom of the window. */
  up?: boolean;
  /** `dialog` for popovers that hold form controls instead of commands. */
  role?: "menu" | "dialog";
  onOpenChange?: (open: boolean) => void;
  children: (close: () => void) => ReactNode;
}

/** Button with a popover. Closes on an outside click and on Escape. */
export function Menu({
  trigger,
  title,
  buttonClassName = "gem-icon-btn",
  align = "right",
  up = false,
  role = "menu",
  onOpenChange,
  children,
}: MenuProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const notify = useRef(onOpenChange);
  notify.current = onOpenChange;

  useEffect(() => {
    if (!open) return;
    notify.current?.(true);
    const onDown = (e: MouseEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Escape closes an open list inside the popover first.
      if (rootRef.current?.querySelector(".ct-select.open")) return;
      e.stopPropagation();
      setOpen(false);
      buttonRef.current?.focus();
    };
    // The Gemini page is a separate native view: a click on it only takes the focus away.
    const onBlur = () => setOpen(false);
    window.addEventListener("blur", onBlur);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("blur", onBlur);
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey, true);
      notify.current?.(false);
    };
  }, [open]);

  return (
    <div className="ct-menu" ref={rootRef}>
      <button
        ref={buttonRef}
        type="button"
        className={`${buttonClassName} ${open ? "active" : ""}`}
        onClick={() => setOpen((o) => !o)}
        title={title}
        aria-label={title}
        aria-haspopup={role}
        aria-expanded={open}
      >
        {trigger}
      </button>
      {open && (
        <div
          className={`ct-popover ct-menu-popover align-${align} ${up ? "up" : ""}`}
          role={role}
          aria-label={title}
        >
          {children(() => setOpen(false))}
        </div>
      )}
    </div>
  );
}

export function MenuItem({
  icon,
  label,
  hint,
  disabled,
  checked,
  onClick,
}: {
  icon?: ReactNode;
  label: string;
  hint?: string;
  disabled?: boolean;
  checked?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      role={checked === undefined ? "menuitem" : "menuitemcheckbox"}
      aria-checked={checked}
      className={`ct-menu-item ${checked ? "checked" : ""}`}
      disabled={disabled}
      onClick={onClick}
    >
      {icon}
      <span className="ct-menu-item-text">
        <span>{label}</span>
        {hint && <small>{hint}</small>}
      </span>
      {checked && <Check size={15} className="ct-menu-tick" aria-hidden="true" />}
    </button>
  );
}
