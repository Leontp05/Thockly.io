/**
 * Thockly UI — cartoony animated control panel.
 * Tabs: Keys (key test + pack gallery), Sound (sliders + room), Rules, About.
 */
import { useCallback, useEffect, useState } from "react";
import { motion } from "framer-motion";
import { api, type AppStateDto, type Rule, type Settings } from "./api";
import KeyTest from "./components/KeyTest";
import PackGallery from "./components/PackGallery";
import SoundControls from "./components/SoundControls";
import RulesEditor from "./components/RulesEditor";
import PrivacyNote from "./components/PrivacyNote";

type Tab = "keys" | "sound" | "rules" | "about";

const TABS: { id: Tab; label: string; color: string }[] = [
  { id: "keys", label: "Keys", color: "bg-lemon" },
  { id: "sound", label: "Sound", color: "bg-sky" },
  { id: "rules", label: "Rules", color: "bg-grape text-white" },
  { id: "about", label: "About", color: "bg-mint" },
];

export default function App() {
  const [tab, setTab] = useState<Tab>("keys");
  const [state, setState] = useState<AppStateDto | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setState(await api.getAppState());
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    refresh();
    const t = setInterval(refresh, 3000); // context chips stay fresh
    return () => clearInterval(t);
  }, [refresh]);

  const patchSettings = (s: Settings) => {
    setState((prev) => (prev ? { ...prev, settings: s } : prev));
  };

  const patchRules = (rules: Rule[]) => {
    setState((prev) =>
      prev ? { ...prev, settings: { ...prev.settings, rules } } : prev
    );
  };

  if (error) {
    return (
      <div className="p-8">
        <div className="sticker p-6 bg-coral text-white">
          <b>Cannot reach the Thockly backend.</b>
          <p className="mt-2 text-sm">{error}</p>
        </div>
      </div>
    );
  }

  if (!state) {
    return (
      <div className="h-full flex items-center justify-center">
        <motion.div
          animate={{ rotate: [0, -6, 6, 0] }}
          transition={{ repeat: Infinity, duration: 1.2 }}
          className="sticker px-6 py-3 font-extrabold text-xl bg-lemon"
        >
          Warming up the switches…
        </motion.div>
      </div>
    );
  }

  const s = state.settings;

  return (
    <div className="h-full flex flex-col p-6 gap-5">
      {/* Header */}
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-3">
          <motion.span
            animate={{ rotate: [0, -8, 8, 0] }}
            transition={{ repeat: Infinity, duration: 3 }}
            className={`sticker-btn justify-center w-12 h-12 text-2xl ${s.enabled ? "bg-mint" : "bg-white"}`}
          >
            ⌨
          </motion.span>
          <div>
            <h1 className="text-3xl font-extrabold leading-none">Thockly</h1>
            <p className="text-sm opacity-70 font-bold">
              {s.enabled ? "typing sounds ON" : "sounds OFF"} · pack: {state.current_pack.name || "none"}
            </p>
          </div>
        </div>
        {/* context chips */}
        <div className="flex gap-2 text-xs font-extrabold">
          <span className={`border-[3px] border-ink rounded-full px-3 py-1 shadow-sticker-sm ${state.muted_by_rules ? "bg-coral text-white" : "bg-white"}`}>
            {state.muted_by_rules ? "MUTED (rules)" : "LIVE"}
          </span>
          <span className="bg-white border-[3px] border-ink rounded-full px-3 py-1 shadow-sticker-sm">
            mic: {state.context["mic_in_use"] === "true" ? "busy" : "free"}
          </span>
          <span className="bg-white border-[3px] border-ink rounded-full px-3 py-1 shadow-sticker-sm">
            app: {state.context["foreground_process"] || "?"}
          </span>
        </div>
      </div>

      {/* Tabs */}
      <div className="flex gap-3">
        {TABS.map((t) => (
          <motion.button
            key={t.id}
            whileTap={{ scale: 0.94 }}
            onClick={() => setTab(t.id)}
            className={`tab-pill ${tab === t.id ? `${t.color} shadow-sticker` : "bg-white opacity-70"}`}
          >
            {t.label}
          </motion.button>
        ))}
      </div>

      {/* Tab content */}
      <div className="flex-1 overflow-y-auto pr-1">
        {tab === "keys" && (
          <div className="flex flex-col gap-5">
            <KeyTest />
            <div>
              <h2 className="font-extrabold text-xl mb-3">Sound packs</h2>
              <PackGallery
                packs={state.packs}
                currentId={state.current_pack.id}
                onChange={(id) => api.setPack(id).then(refresh)}
              />
            </div>
          </div>
        )}
        {tab === "sound" && <SoundControls settings={s} onSettings={patchSettings} />}
        {tab === "rules" && (
          <RulesEditor rules={s.rules} packs={state.packs.map((p) => p.id)} onChange={patchRules} />
        )}
        {tab === "about" && (
          <div className="flex flex-col gap-5">
            <PrivacyNote />
            <div className="sticker p-5 bg-white">
              <span className="font-extrabold text-xl">Good to know</span>
              <ul className="mt-3 space-y-2 text-sm font-semibold list-disc list-inside">
                <li><b>Ctrl+Alt+K</b> toggles sounds globally, even when the window is closed to the tray.</li>
                <li>Closing this window keeps Thockly running in the system tray.</li>
                <li>Bluetooth headphones add 100–200 ms of delay — that is a Bluetooth limitation, not Thockly.</li>
                <li>If your antivirus complains about the keyboard hook: Thockly only watches key codes to play sounds. See the About tab privacy statement.</li>
              </ul>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
