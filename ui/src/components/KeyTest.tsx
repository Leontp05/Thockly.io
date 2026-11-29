/**
 * KeyTest — a big cartoon on-screen keyboard section.
 * Type anywhere in this window (the app captures global keys anyway) and the
 * on-screen keys bounce and light up. Also serves as the pack preview pad:
 * clicking a key plays that group through the current pack.
 */
import { useEffect, useState } from "react";
import { motion } from "framer-motion";
import { api } from "../api";

const ROWS: string[][] = [
  ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"],
  ["A", "S", "D", "F", "G", "H", "J", "K", "L"],
  ["Z", "X", "C", "V", "B", "N", "M"],
];

const GROUP_COLORS: Record<string, string> = {
  alpha: "bg-lemon",
  space: "bg-sky",
  enter: "bg-mint",
  backspace: "bg-coral",
  modifier: "bg-grape",
};

// Logical key -> sound group (mirrors the Rust key map defaults).
function groupOf(label: string): string {
  if (label === "Space") return "space";
  if (label === "Enter") return "enter";
  if (label === "Backspace") return "backspace";
  if (label === "Shift") return "modifier";
  return "alpha";
}

export default function KeyTest() {
  const [hit, setHit] = useState<Record<string, number>>({});

  // Animate on real keystrokes anywhere in the window.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const label =
        e.key === " " ? "Space" :
        e.key === "Enter" ? "Enter" :
        e.key === "Backspace" ? "Backspace" :
        e.key === "Shift" ? "Shift" :
        /^[a-zA-Z]$/.test(e.key) ? e.key.toUpperCase() : null;
      if (label) {
        setHit((h) => ({ ...h, [label]: (h[label] ?? 0) + 1 }));
        setTimeout(() => setHit((h) => ({ ...h, [label]: Math.max(0, (h[label] ?? 1) - 1) })), 160);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const bounce = (n: number) => ({
    animate: { scale: n > 0 ? 0.82 : 1, y: n > 0 ? 4 : 0 },
    transition: { type: "spring" as const, stiffness: 600, damping: 22 },
  });

  const KeyCap = ({ label, wide = 1 }: { label: string; wide?: number }) => {
    const g = groupOf(label);
    const n = hit[label] ?? 0;
    return (
      <motion.button
        {...bounce(n)}
        onClick={() => api.previewKey(g)}
        className={`sticker-btn justify-center ${n > 0 ? GROUP_COLORS[g] : "bg-white"} font-toon font-extrabold`}
        style={{ width: `${wide * 44}px`, height: "44px" }}
        title={`Preview "${g}" group`}
      >
        {label}
      </motion.button>
    );
  };

  return (
    <div className="sticker p-5 bg-paper">
      <div className="flex flex-col items-center gap-2">
        <div className="flex gap-1.5">{ROWS[0].map((k) => <KeyCap key={k} label={k} />)}</div>
        <div className="flex gap-1.5">{ROWS[1].map((k) => <KeyCap key={k} label={k} />)}</div>
        <div className="flex gap-1.5">
          <KeyCap label="Shift" wide={2} />
          {ROWS[2].map((k) => <KeyCap key={k} label={k} />)}
        </div>
        <div className="flex gap-1.5">
          <KeyCap label="Backspace" wide={2} />
          <KeyCap label="Space" wide={6} />
          <KeyCap label="Enter" wide={2} />
        </div>
      </div>
      <p className="text-center text-sm mt-4 opacity-70">
        Type anywhere — keys bounce along. Click a key to preview its sound group.
      </p>
    </div>
  );
}
