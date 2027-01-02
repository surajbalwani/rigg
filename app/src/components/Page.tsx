export function PageHeader({ eyebrow, title, description }: { eyebrow: string; title: string; description: string }) {
  return (
    <header className="mb-8">
      <p className="font-mono text-[11px] uppercase tracking-[0.14em] text-accent">{eyebrow}</p>
      <h1 className="mt-2 text-[30px] font-semibold leading-tight tracking-tight">{title}</h1>
      <p className="mt-1.5 text-[14px] text-muted">{description}</p>
    </header>
  );
}
