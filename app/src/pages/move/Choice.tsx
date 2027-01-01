import { useId } from 'react';
import type { MoveScan } from '../../api/move';
import { APP_NAME } from '../../brand';
import Card from './Card';
import { freshLine, moveLine, question } from './model';

export type Way = 'move' | 'fresh' | 'self';

const BUTTON_LABEL: Record<Way, string> = { move: 'Move everything', fresh: 'Start fresh', self: 'Show the steps' };
const NOTE = 'mt-3 text-[13px] text-muted';

export default function Choice({
  scan,
  way,
  onWay,
  note,
  onNext,
  onSkip,
}: {
  scan: MoveScan;
  way: Way;
  onWay: (way: Way) => void;
  /** What happened that brought the user back here. */
  note: 'stopped' | 'changed' | null;
  onNext: () => void;
  onSkip: () => void;
}) {
  const options: { way: Way; title: string; text: string }[] = [
    { way: 'move', title: 'Move everything', text: moveLine(scan) },
    { way: 'fresh', title: 'Start fresh', text: freshLine(scan) },
    {
      way: 'self',
      title: 'Do it myself',
      text: `${APP_NAME} shows the steps and checks each one off. You remove things yourself.`,
    },
  ];
  // Only what the app itself would do: by hand, it asks Windows for nothing and adds nothing.
  const notes = [
    ...(way !== 'self' && scan.asksPermission ? ['Windows will ask for your permission.'] : []),
    ...(way !== 'self' && scan.needsPath ? [`${APP_NAME} is also added to your PATH.`] : []),
  ];
  return (
    <Card
      title="You already have Node on this PC"
      quiet={{ label: 'Skip for now', onClick: onSkip }}
      main={{ label: BUTTON_LABEL[way], onClick: onNext }}
    >
      <p className="text-[14px] leading-normal text-muted">{question(scan)}</p>
      {note === 'stopped' && (
        <p role="status" className={NOTE}>
          Stopped. Nothing was removed.
        </p>
      )}
      {note === 'changed' && (
        <p role="alert" className="mt-3 text-[13px] text-update">
          What is on your PC changed. Have another look.
        </p>
      )}
      <fieldset className="m-0 mt-2 min-w-0 border-0 p-0">
        <legend className="sr-only">What to do</legend>
        {options.map((o) => (
          <Option key={o.way} {...o} checked={way === o.way} onChange={() => onWay(o.way)} />
        ))}
      </fieldset>
      {notes.length > 0 && <p className={NOTE}>{notes.join(' ')}</p>}
    </Card>
  );
}

function Option({
  way,
  title,
  text,
  checked,
  onChange,
}: {
  way: Way;
  title: string;
  text: string;
  checked: boolean;
  onChange: () => void;
}) {
  const id = useId();
  return (
    <label className="mt-3 flex cursor-pointer items-start gap-3.5 rounded-control border border-line-3 bg-raised p-4 has-checked:border-2 has-checked:border-accent has-checked:p-[15px]">
      <input
        type="radio"
        name="move-way"
        value={way}
        checked={checked}
        onChange={onChange}
        aria-labelledby={`${id}t`}
        aria-describedby={`${id}d`}
        className="mt-[3px] size-[18px] shrink-0 accent-accent"
      />
      <span>
        <span className="block text-[16px] font-medium leading-snug">
          <span id={`${id}t`}>{title}</span>
          {way === 'move' && <span className="ml-1.5 text-[12px] font-normal text-accent">Recommended</span>}
        </span>
        <span id={`${id}d`} className="mt-0.5 block text-[14px] leading-normal text-muted">
          {text}
        </span>
      </span>
    </label>
  );
}
