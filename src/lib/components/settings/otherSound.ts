/** What happens to music, videos and everything else that plays while you dictate. */
export type OtherSound = 'keep' | 'pause' | 'lower' | 'mute';

/** The saved settings behind the choice. `volume` is 0 to 100, and 100 leaves the sound alone. */
export type OtherSoundState = { volume: number; pauses: boolean };

/** What this computer or phone can do. Lowering needs Linux. Pausing needs Linux or Windows. */
export type OtherSoundSupport = { canLower: boolean; canPause: boolean };

export function otherSoundChoice({ volume, pauses }: OtherSoundState, { canPause }: OtherSoundSupport): OtherSound {
  if (volume <= 0) return 'mute';
  if (volume < 100) return 'lower';
  return pauses && canPause ? 'pause' : 'keep';
}

export function otherSoundOptions({ canLower, canPause }: OtherSoundSupport): { value: OtherSound; label: string }[] {
  return [
    { value: 'keep', label: 'Keep playing' },
    ...(canPause ? [{ value: 'pause' as const, label: 'Pause' }] : []),
    ...(canLower ? [{ value: 'lower' as const, label: 'Turn down' }] : []),
    { value: 'mute', label: 'Mute' },
  ];
}

/** The settings to save for a choice. "Keep playing" turns pausing off too, so nothing touches the music. */
export function otherSoundSettings(choice: OtherSound, current: OtherSoundState, lastLowered: number): OtherSoundState {
  switch (choice) {
    case 'keep': return { volume: 100, pauses: false };
    case 'pause': return { volume: 100, pauses: true };
    case 'lower': return { volume: lastLowered, pauses: current.volume < 100 && current.pauses };
    case 'mute': return { volume: 0, pauses: current.volume < 100 && current.pauses };
  }
}
