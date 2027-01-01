/** On every screen while developer mode is on, so the sandbox is never taken for the real PC. */
export default function DeveloperBar({
  toggle,
}: {
  /** The way into Dev options while there is no sidebar to hold it. */
  toggle?: { open: boolean; onToggle: () => void };
}) {
  return (
    <div className="relative shrink-0 border-b border-update/40 bg-update/10 py-1 text-center text-[12px] font-medium text-update">
      <p>Developer mode: nothing here touches your PC</p>
      {toggle && (
        <button
          type="button"
          aria-pressed={toggle.open}
          onClick={toggle.onToggle}
          className="absolute inset-y-0 right-2 cursor-pointer rounded-control px-2 underline aria-pressed:bg-update/20"
        >
          Dev options
        </button>
      )}
    </div>
  );
}
