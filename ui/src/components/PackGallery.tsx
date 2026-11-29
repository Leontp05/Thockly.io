/**
 * PackGallery — pick a sound pack, preview it, see licenses.
 * Cards wobble playfully on hover (cartoony style).
 */
import { motion } from "framer-motion";
import { api, type PackInfo } from "../api";

export default function PackGallery({
  packs,
  currentId,
  onChange,
}: {
  packs: PackInfo[];
  currentId: string;
  onChange: (id: string) => void;
}) {
  return (
    <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
      {packs.map((p) => {
        const active = p.id === currentId;
        return (
          <motion.button
            key={p.id}
            whileHover={{ rotate: active ? 0 : -1.5, scale: 1.03 }}
            whileTap={{ scale: 0.96 }}
            onClick={() => onChange(p.id)}
            className={`sticker p-4 text-left cursor-pointer ${
              active ? "bg-mint" : "bg-white"
            }`}
          >
            <div className="flex items-center justify-between">
              <span className="font-extrabold text-lg leading-tight">{p.name}</span>
              {active && (
                <motion.span
                  initial={{ scale: 0 }}
                  animate={{ scale: 1, rotate: [0, -12, 10, 0] }}
                  className="bg-lemon border-[3px] border-ink rounded-full px-2 py-0.5 text-sm font-extrabold shadow-sticker-sm"
                >
                  ON
                </motion.span>
              )}
            </div>
            <p className="text-sm mt-2 opacity-80 min-h-[48px]">{p.description}</p>
            <div className="flex items-center justify-between mt-2 text-xs font-bold opacity-70">
              <span>by {p.author || "unknown"}</span>
              <span className="bg-white border-2 border-ink rounded-full px-2 py-0.5">
                {p.license || "unlicensed"}
              </span>
            </div>
          </motion.button>
        );
      })}
      {packs.length === 0 && (
        <div className="sticker p-6 bg-white col-span-full">
          No packs found. Run <code className="font-bold">python tools/generate_packs.py</code>{" "}
          to build the demo packs.
        </div>
      )}
    </div>
  );
}
