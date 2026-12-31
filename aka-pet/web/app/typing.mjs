import { tokenizeTypingUnits } from '../stickers.mjs';

const TYPE_PAUSE = /[,.!?;:…，。！？；：、]/;

// Reserve at least half of a short line's interval for reading the completed text.
export function typeBeat(beat, speed, render, finish) {
  const units = tokenizeTypingUnits(beat.text);
  const cap = beat.intervalMs ? (beat.intervalMs / 2 - 30) / Math.max(1, units.length - 1) : Infinity;
  let pos = 0, rendered = '', stopped = false;
  const step = () => {
    if (stopped) return;
    const unit = units[pos++];
    rendered += unit.token;
    if (pos === units.length) return finish();
    render(rendered, beat.literal);
    if (stopped) return;
    const delay = unit.isSticker ? 70 : (TYPE_PAUSE.test(unit.token) ? 165 : 46);
    timer = setTimeout(step, Math.min(cap, delay * 100 / speed));
  };
  let timer = setTimeout(step, 30);
  return () => {
    stopped = true;
    clearTimeout(timer);
  };
}
