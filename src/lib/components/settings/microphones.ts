export interface MicrophoneChoice {
  id: string;
  name: string;
  system: boolean;
}

export interface MicrophoneChoices {
  devices: MicrophoneChoice[];
  default_name: string | null;
}

export const NO_MICROPHONES: MicrophoneChoices = { devices: [], default_name: null };

export function pickableMicrophones({ devices }: MicrophoneChoices, saved: string, everything: boolean): MicrophoneChoice[] {
  return everything ? devices : devices.filter((device) => !device.system || device.id === saved);
}

export function currentMicrophone({ devices }: MicrophoneChoices, saved: string, loaded: boolean): { name: string; missing: boolean } {
  const found = devices.find((device) => device.id === saved);
  if (!saved || found) return { name: found?.name ?? '', missing: false };
  return { name: saved.match(/CARD=([^,]+)/)?.[1] ?? saved, missing: loaded };
}

export function testVerdict(peak: number): string {
  if (peak < 0.02) return 'Nothing heard. Check that the microphone is on and not muted.';
  if (peak < 0.12) return 'Very quiet. Move closer or raise the gain.';
  if (peak > 0.97) return 'Loud enough to distort. Lower the gain a little.';
  return 'Sounds good.';
}
