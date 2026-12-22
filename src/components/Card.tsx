import type { ReactNode } from "react";

export function Card({
  title,
  description,
  icon,
  actions,
  children,
  className = "",
}: {
  title?: string;
  description?: string;
  icon?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section
      className={`rounded-xl border border-slate-800 bg-slate-900/70 shadow-lg shadow-black/20 ${className}`}
    >
      {(title || actions) && (
        <header className="flex items-start justify-between gap-4 border-b border-slate-800/80 px-5 py-4">
          <div className="flex items-start gap-3">
            {icon && <div className="mt-0.5 text-sky-400">{icon}</div>}
            <div>
              {title && <h2 className="text-sm font-semibold text-slate-100">{title}</h2>}
              {description && (
                <p className="mt-0.5 text-xs leading-relaxed text-slate-400">{description}</p>
              )}
            </div>
          </div>
          {actions && <div className="flex shrink-0 items-center gap-2">{actions}</div>}
        </header>
      )}
      <div className="px-5 py-4">{children}</div>
    </section>
  );
}
