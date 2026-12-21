import { RIDGE_ARTWORK } from "./ridgeArtwork";

/** Ridge's horizon mark in the surrounding UI's text colour. */
export function RidgeMark({ size, className, viewBox = RIDGE_ARTWORK.markViewBox }: { size: number; className?: string; viewBox?: string }) {
  return (
    <svg width={size} height={size} viewBox={viewBox} className={className} aria-hidden fill="currentColor">
      <path d={RIDGE_ARTWORK.ridge.d} />
      <rect {...RIDGE_ARTWORK.bar} fill="currentColor" />
    </svg>
  );
}
