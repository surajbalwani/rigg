import type { Tone } from '../pages/toolchains/model';

export type TextTone = Tone | 'outside';

export const TONE_TEXT: Record<TextTone, string> = {
  accent: 'text-accent',
  info: 'text-info',
  warn: 'text-update',
  danger: 'text-danger',
  muted: 'text-muted',
  outside: 'text-outside',
};

export const TONE_BG: Record<Tone, string> = {
  accent: 'bg-accent',
  info: 'bg-info',
  warn: 'bg-update',
  danger: 'bg-danger',
  muted: 'bg-[#9aa6a1]',
};
