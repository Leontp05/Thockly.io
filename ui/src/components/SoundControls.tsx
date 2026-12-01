/**
 * SoundControls — master switch, volume, stereo width, jitter, room preset.
 * Sliders use the chunky toon-range style; the master switch is a big
 * springy toggle.
 */
import { motion } from "framer-motion";
import { api, type Settings } from "../api";

const ROOMS = [
  { id: "desk", label: "Desk", color: "bg-lemon" },
  { id: "small_room", label: "Small Room", color: "bg-sky" },
  { id: "studio", label: "Studio", color: "bg-mint" },
];

function Slider({
  label,
  value,
  min,
  max,
  step,
  fmt,
  onChange,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  fmt: (v: number) => string;
  onChange: (v: number) => void;
}) {
  return (
    <div className="mb-5">
      <div className="flex justify-between font-bold mb-1">
        <span>{label}</span>
        <span className="bg-white border-2 border-ink rounded-full px-3 shadow-sticker-sm">
          {fmt(value)}
        </span>
      </div>
      <input
        type="range"
        className="toon-range w-full"
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(e) => onChange(parseFloat(e.target.value))}
      />
    </div>
  );
}

export default function SoundControls({
  settings,
  onSettings,
}: {
  settings: Settings;
  onSettings: (s: Settings) => void;
}) {
  const patch = (p: Partial<Settings>) => onSettings({ ...settings, ...p });

  return (
    <div className="grid grid-cols-1 md:grid-cols-2 gap-5">
      <div className="sticker p-5">
        {/* Big cartoon master toggle */}
        <div className="flex items-center justify-between mb-6">
          <span className="font-extrabold text-xl">Sounds</span>
          <motion.button
            whileTap={{ scale: 0.9 }}
            onClick={() => api.setEnabled(!settings.enabled).then(() => patch({ enabled: !settings.enabled }))}
            className={`w-24 h-11 rounded-full border-[3px] border-ink shadow-sticker-sm relative cursor-pointer ${
              settings.enabled ? "bg-mint" : "bg-white"
            }`}
          >
            <motion.span
              animate={{ x: settings.enabled ? 48 : 0 }}
              transition={{ type: "spring", stiffness: 500, damping: 25 }}
              className="absolute top-[3px] left-[3px] w-8 h-8 rounded-full bg-white border-[3px] border-ink"
            />
          </motion.button>
        </div>

        <Slider
          label="Volume"
          value={settings.volume}
          min={0}
          max={1}
          step={0.01}
          fmt={(v) => `${Math.round(v * 100)}%`}
          onChange={(v) => {
            patch({ volume: v });
            api.setVolume(v);
          }}
        />
        <Slider
          label="Stereo width"
          value={settings.stereo_width}
          min={0}
          max={1}
          step={0.01}
          fmt={(v) => `${Math.round(v * 100)}%`}
          onChange={(v) => {
            patch({ stereo_width: v });
            api.setStereoWidth(v);
          }}
        />
        <Slider
          label="Pitch jitter"
          value={settings.pitch_jitter_cents}
          min={0}
          max={60}
          step={1}
          fmt={(v) => `${Math.round(v)} cents`}
          onChange={(v) => {
            patch({ pitch_jitter_cents: v });
            api.setJitter(v, settings.volume_jitter);
          }}
        />
        <Slider
          label="Volume jitter"
          value={settings.volume_jitter}
          min={0}
          max={0.3}
          step={0.01}
          fmt={(v) => `${Math.round(v * 100)}%`}
          onChange={(v) => {
            patch({ volume_jitter: v });
            api.setJitter(settings.pitch_jitter_cents, v);
          }}
        />

        {/* Start with Windows — writes the HKCU Run key */}
        <button
          onClick={() => {
            const next = !settings.start_with_windows;
            api.setStartWithWindows(next).then(() => patch({ start_with_windows: next }));
          }}
          className={`sticker-btn justify-between px-4 py-2.5 w-full mt-2 ${
            settings.start_with_windows ? "bg-sky" : "bg-white"
          }`}
          title="Launch Thockly (minimized to tray) when Windows starts"
        >
          <span className="font-extrabold text-sm">Start with Windows</span>
          <span className="text-xs font-bold opacity-70">
            {settings.start_with_windows ? "ON" : "OFF"}
          </span>
        </button>
      </div>

      <div className="sticker p-5">
        <span className="font-extrabold text-xl">Room</span>
        <p className="text-sm opacity-70 mt-1 mb-4">
          Adds a light room character (baked at pack switch — zero extra CPU while typing).
        </p>
        <div className="flex flex-col gap-3">
          {ROOMS.map((r) => {
            const active = settings.room === r.id;
            return (
              <motion.button
                key={r.id}
                whileTap={{ scale: 0.97 }}
                onClick={() => api.setRoom(r.id).then(() => patch({ room: r.id }))}
                className={`sticker-btn justify-between px-4 py-3 ${active ? r.color : "bg-white"}`}
              >
                <span className="font-extrabold">{r.label}</span>
                <span className="text-xs font-bold opacity-70">
                  {r.id === "desk" ? "dry" : r.id === "small_room" ? "60 ms tail" : "140 ms tail"}
                </span>
              </motion.button>
            );
          })}
        </div>
      </div>
    </div>
  );
}
