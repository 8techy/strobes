/**
 * A blocking confirmation for actions that change the car's state.
 *
 * `useConfirm` returns the dialog element to render and an `ask` function that
 * resolves to true only when the user presses the confirm button.
 */

import { useCallback, useRef, useState, type ReactNode } from "react";

interface Request {
  title: string;
  body: ReactNode;
  confirmLabel: string;
  danger?: boolean;
}

export function useConfirm(): [ReactNode, (request: Request) => Promise<boolean>] {
  const [request, setRequest] = useState<Request | null>(null);
  const resolver = useRef<((answer: boolean) => void) | null>(null);

  const ask = useCallback((next: Request) => {
    setRequest(next);
    return new Promise<boolean>((resolve) => {
      resolver.current = resolve;
    });
  }, []);

  function answer(value: boolean) {
    resolver.current?.(value);
    resolver.current = null;
    setRequest(null);
  }

  const dialog = request ? (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ backgroundColor: "rgba(0, 0, 0, 0.72)" }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="confirm-title"
    >
      <div className="card w-full max-w-md p-5">
        <h3
          id="confirm-title"
          className="mb-2 text-base font-bold text-[var(--color-ink-100)]"
        >
          {request.title}
        </h3>
        <div className="mb-4 space-y-2 text-sm leading-relaxed text-[var(--color-ink-300)]">
          {request.body}
        </div>
        <div className="flex justify-end gap-2">
          <button className="btn btn-ghost" onClick={() => answer(false)}>
            Cancel
          </button>
          <button
            className={request.danger ? "btn btn-danger" : "btn btn-primary"}
            onClick={() => answer(true)}
          >
            {request.confirmLabel}
          </button>
        </div>
      </div>
    </div>
  ) : null;

  return [dialog, ask];
}

/** Text for the clear-codes confirmation, shared by Safety and Vehicle. */
export const CLEAR_CODES_REQUEST = {
  title: "Clear fault codes?",
  body: (
    <>
      <p>
        This erases stored fault codes on the front and rear electronics modules
        (the standard clear, <span className="mono">14 FF FF FF</span>). A
        technician will no longer see them.
      </p>
      <p>
        Strobes saves the codes to its wire log first. It never clears the
        secondary (info) memory.
      </p>
    </>
  ),
  confirmLabel: "Clear codes",
  danger: true,
};
