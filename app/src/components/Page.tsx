import type { ReactNode } from 'react';

export function PageHeader({ eyebrow, title, description }: { eyebrow: string; title: string; description: string }) {
  return (
    <header className="mb-8">
      <p className="font-mono text-[11px] uppercase tracking-[0.14em] text-accent">{eyebrow}</p>
      <h1 className="mt-2 text-[30px] font-semibold leading-tight tracking-tight">{title}</h1>
      <p className="mt-1.5 text-[14px] text-muted">{description}</p>
    </header>
  );
}

export function EmptyState({ icon, title, children }: { icon: ReactNode; title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col items-center rounded-card border border-dashed border-line-3 bg-surface px-8 py-16 text-center">
      <div className="mb-4 grid size-11 place-items-center rounded-control border border-line-2 bg-raised text-accent">
        {icon}
      </div>
      <h2 className="text-[16px] font-semibold">{title}</h2>
      <p className="mt-1.5 max-w-md text-[14px] leading-relaxed text-muted">{children}</p>
    </section>
  );
}
