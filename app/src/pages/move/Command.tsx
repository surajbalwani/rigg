import { useState } from 'react';
import { asSetupError, openAppsSettings, SetupCallError } from '../../api/setup';
import { BUTTON } from '../../components/Modal';

/** A command to run, with a button that copies it. */
export function Command({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);
  const copy = () =>
    void navigator.clipboard.writeText(command).then(
      () => setCopied(true),
      () => {}, // no clipboard: the text can still be selected
    );
  return (
    <div className="mt-1.5 flex items-center gap-2">
      <code className="min-w-0 flex-1 select-text break-words rounded-control bg-bg px-2.5 py-1.5 font-mono text-[12px]">
        {command}
      </code>
      <button type="button" aria-label={`Copy: ${command}`} onClick={copy} className={`${BUTTON} shrink-0`}>
        {copied ? 'Copied' : 'Copy'}
      </button>
    </div>
  );
}

/** Opens the Windows page where programs are uninstalled. */
export function OpenWindowsSettings() {
  const [error, setError] = useState<string | null>(null);
  const open = async () => {
    setError(null);
    try {
      await openAppsSettings();
    } catch (e) {
      setError((e instanceof SetupCallError ? e.error : asSetupError(e)).message);
    }
  };
  return (
    <div className="mt-1.5">
      <button type="button" onClick={() => void open()} className={BUTTON}>
        Open Windows Settings
      </button>
      {error && (
        <p role="alert" className="mt-1.5 text-[13px] text-danger">
          {error}
        </p>
      )}
    </div>
  );
}
