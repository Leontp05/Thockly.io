/**
 * RulesEditor — ordered context rules: "if mic is in use -> mute", etc.
 * Rules render as stacked cartoon cards; drag-free reorder via arrows keeps
 * the code simple and predictable.
 */
import { motion, AnimatePresence } from "framer-motion";
import { api, type Action, type Condition, type Rule } from "../api";

function condLabel(c: Condition): string {
  switch (c.when) {
    case "mic_in_use": return "Microphone is in use";
    case "no_headphones": return "No headphones connected";
    case "process_is": return "App is focused:";
    case "always": return "Always";
  }
}

function actionLabel(a: Action): string {
  return a.then === "mute" ? "Mute Thockly" : `Use pack "${a.arg}"`;
}

// Conditions offered for a new mute rule. Per-app rules start as "app.exe"
// and the name is edited in place on the rule card.
const MUTE_CONDITIONS: { label: string; condition: Condition }[] = [
  { label: "Microphone is in use", condition: { when: "mic_in_use" } },
  { label: "No headphones connected", condition: { when: "no_headphones" } },
  { label: "A specific app is focused", condition: { when: "process_is", arg: "app.exe" } },
];

function setCondition(rules: Rule[], i: number, condition: Condition): Rule[] {
  return rules.map((r, j) => (j === i ? { ...r, condition } : r));
}

export default function RulesEditor({
  rules,
  packs,
  onChange,
}: {
  rules: Rule[];
  packs: string[];
  onChange: (r: Rule[]) => void;
}) {
  const update = (next: Rule[]) => {
    onChange(next);
    api.setRules(next);
  };

  const move = (i: number, dir: -1 | 1) => {
    const j = i + dir;
    if (j < 0 || j >= rules.length) return;
    const next = [...rules];
    [next[i], next[j]] = [next[j], next[i]];
    update(next);
  };

  return (
    <div className="sticker p-5">
      <div className="flex items-center justify-between mb-4">
        <div>
          <span className="font-extrabold text-xl">Context rules</span>
          <p className="text-sm opacity-70">
            First match wins. Mute rules short-circuit everything below them.
          </p>
        </div>
        <div className="flex gap-2">
          <select
            className="sticker-btn bg-lemon px-3 py-2 text-sm"
            defaultValue=""
            onChange={(e) => {
              const choice = MUTE_CONDITIONS[Number(e.target.value)];
              if (!choice) return;
              e.target.value = "";
              update([
                ...rules,
                { condition: choice.condition, action: { then: "mute" }, enabled: true },
              ]);
            }}
          >
            <option value="">+ Mute rule…</option>
            {MUTE_CONDITIONS.map((c, i) => (
              <option key={c.label} value={i}>
                {c.label}
              </option>
            ))}
          </select>
          <select
            className="sticker-btn bg-white px-3 py-2 text-sm"
            defaultValue=""
            onChange={(e) => {
              const packId = e.target.value;
              if (!packId) return;
              e.target.value = "";
              // Per-app pack rule; rename "app.exe" on the card, e.g. "winword.exe".
              update([...rules, { condition: { when: "process_is", arg: "app.exe" }, action: { then: "use_pack", arg: packId }, enabled: true }]);
            }}
          >
            <option value="">+ Pack rule for an app…</option>
            {packs.map((p) => (
              <option key={p} value={p}>use pack {p}</option>
            ))}
          </select>
        </div>
      </div>

      <AnimatePresence initial={false}>
        {rules.map((r, i) => (
          <motion.div
            // Index key: a rule's identity is its position; a content key would
            // remount the card on every keystroke in the process-name field.
            key={i}
            initial={{ opacity: 0, y: -8 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, x: 40 }}
            className={`sticker-btn justify-between px-4 py-3 mb-2 ${r.enabled ? "bg-white" : "bg-paper opacity-60"}`}
          >
            <div className="flex items-center gap-3 flex-wrap">
              <span className="bg-ink text-white rounded-lg px-2 py-0.5 text-sm font-extrabold">
                {i + 1}
              </span>
              <span className="font-bold">
                IF {condLabel(r.condition)}
                {r.condition.when === "process_is" && (
                  <input
                    value={r.condition.arg}
                    spellCheck={false}
                    placeholder="winword.exe"
                    title="Process name, e.g. winword.exe, chrome.exe, Code.exe (case-insensitive)"
                    onChange={(e) =>
                      update(setCondition(rules, i, { when: "process_is", arg: e.target.value }))
                    }
                    onClick={(e) => e.stopPropagation()}
                    className="sticker-btn bg-paper px-2 py-0.5 mx-2 w-44 text-sm font-bold normal-case"
                  />
                )}{" "}
                <span className="opacity-60">THEN</span> {actionLabel(r.action)}
              </span>
            </div>
            <div className="flex gap-1 text-sm">
              <button className="px-2" title="Up" onClick={() => move(i, -1)}>▲</button>
              <button className="px-2" title="Down" onClick={() => move(i, 1)}>▼</button>
              <button
                className="px-2"
                title={r.enabled ? "Disable" : "Enable"}
                onClick={() => update(rules.map((x, j) => (j === i ? { ...x, enabled: !x.enabled } : x)))}
              >
                {r.enabled ? "◉" : "○"}
              </button>
              <button
                className="px-2 text-coral"
                title="Remove"
                onClick={() => update(rules.filter((_, j) => j !== i))}
              >
                ✕
              </button>
            </div>
          </motion.div>
        ))}
      </AnimatePresence>

      {rules.length === 0 && (
        <p className="text-sm opacity-60 py-4 text-center">
          No rules yet — Thockly will play sounds in every app.
        </p>
      )}
    </div>
  );
}
