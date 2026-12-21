/** Ridge's horizon mark in the surrounding UI's text colour. */
export function RidgeMark({ size, className, viewBox = "150 170 950 950" }: { size: number; className?: string; viewBox?: string }) {
  return (
    <svg width={size} height={size} viewBox={viewBox} className={className} aria-hidden fill="currentColor">
      <path d="M243 749 Q244 745 251 739 L345 657 C379 629 401 622 436 614 L514 594 C548 585 566 570 591 548 L739 410 C753 397 768 389 784 389 C806 389 818 401 826 419 L884 552 C897 580 909 589 936 601 C963 613 975 625 984 650 L1013 731 Q1020 749 1000 749 H956 C935 749 921 741 906 722 L802 583 C784 559 770 552 751 552 C729 553 712 561 693 578 L525 726 C508 741 491 749 470 749 Z" />
      <rect x="252" y="794" width="747" height="106" rx="53" />
    </svg>
  );
}
