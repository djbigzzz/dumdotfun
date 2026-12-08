// A coin's round mark: its picture when the page carries one (logic/snapshot.ts, coinLogo),
// else the first letter of its symbol on the coin yellow. The stylesheet gives both the same
// fixed size (24px; `className` makes it larger), so nothing moves when the picture arrives,
// and a picture that does not load gives way to the letter.

import { useState } from 'react';
import { coinLetter, coinLogo } from '../logic/snapshot.ts';
import type { Coin } from '../logic/snapshot.ts';

interface Props {
  readonly coin: Coin;
  /** The side of the square it is drawn in, in pixels (the picture's own width and height). */
  readonly size: number;
  readonly className?: string;
}

export function CoinMark({ coin, size, className }: Props) {
  const logo = coinLogo(coin);
  // The picture that failed to load, so that another coin's picture is still tried.
  const [failed, setFailed] = useState<string | null>(null);
  const extra = className === undefined ? '' : ` ${className}`;
  if (logo !== null && failed !== logo) {
    return <img className={`coin-art${extra}`} src={logo} alt="" width={size} height={size} decoding="async" onError={() => setFailed(logo)} />;
  }
  return (
    <span className={`coin-mark${extra}`} aria-hidden="true">
      {coinLetter(coin)}
    </span>
  );
}
