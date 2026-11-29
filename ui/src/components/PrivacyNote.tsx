/**
 * PrivacyNote — the privacy statement, stated loudly, always visible in the
 * About tab. Mirrors docs/PRIVACY.md.
 */
export default function PrivacyNote() {
  return (
    <div className="sticker p-6 bg-white">
      <div className="flex items-center gap-3 mb-4">
        <span className="bg-mint border-[3px] border-ink rounded-full px-4 py-1 font-extrabold shadow-sticker-sm">
          PRIVACY FIRST
        </span>
        <span className="font-extrabold text-lg">Thockly never records what you type.</span>
      </div>
      <ul className="space-y-2 text-sm font-semibold leading-relaxed list-disc list-inside">
        <li>Thockly looks at <b>key codes</b>, <b>key positions</b> and <b>timing</b> — never characters.</li>
        <li>No keylog. No text capture. No clipboard access. No network transmission of anything you type.</li>
        <li>Everything runs locally in memory; statistics and settings never leave your PC.</li>
        <li>Foreground app detection uses the process name only (e.g. "winword.exe") to pick your sound rules — window titles and document contents are never read.</li>
        <li>Microphone detection reads Windows' own "is the mic busy?" registry flag so Thockly can mute itself during calls. It never listens.</li>
      </ul>
    </div>
  );
}
