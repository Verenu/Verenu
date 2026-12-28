/** Mirrors `MicrophoneChoices` in src-tauri/src/media/input_devices.rs. */
export interface MicrophoneChoice {
  /** What `microphone_device` stores. */
  id: string;
  name: string;
  /** Plumbing such as `pulse` or a second route to the same card, hidden from the short list. */
  system: boolean;
}

export interface MicrophoneChoices {
  devices: MicrophoneChoice[];
  default_name: string | null;
}

export const NO_MICROPHONES: MicrophoneChoices = { devices: [], default_name: null };

/** Real microphones, plus the device in use whatever it is, so nobody's choice disappears from the list. */
export function pickableMicrophones({ devices }: MicrophoneChoices, saved: string, everything: boolean): MicrophoneChoice[] {
  return everything ? devices : devices.filter((device) => !device.system || device.id === saved);
}

/** How to name the saved device. One that is unplugged keeps its place and says so. */
export function currentMicrophone({ devices }: MicrophoneChoices, saved: string, loaded: boolean): { name: string; missing: boolean } {
  const found = devices.find((device) => device.id === saved);
  if (!saved || found) return { name: found?.name ?? '', missing: false };
  return { name: saved.match(/CARD=([^,]+)/)?.[1] ?? saved, missing: loaded };
}

/** What a test heard. `peak` is the loudest level, 0 to 1. */
export function testVerdict(peak: number): string {
  if (peak < 0.02) return 'Nothing heard. Check that the microphone is on and not muted.';
  if (peak < 0.12) return 'Very quiet. Move closer or raise the gain.';
  if (peak > 0.97) return 'Loud enough to distort. Lower the gain a little.';
  return 'Sounds good.';
}
