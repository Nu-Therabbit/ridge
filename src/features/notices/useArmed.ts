import { useEffect, useState } from "react";

const ARM_DELAY_MS = 700;

/** False for the first moments of a request: a click meant for what was there before must not answer it. */
export function useArmed(id: number): boolean {
  const [armed, setArmed] = useState<number | null>(null);
  useEffect(() => {
    const timer = window.setTimeout(() => setArmed(id), ARM_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [id]);
  return armed === id;
}
