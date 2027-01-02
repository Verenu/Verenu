export type OtherSound = 'keep' | 'pause' | 'lower' | 'mute';

export type OtherSoundState = { volume: number; pauses: boolean };

export type OtherSoundSupport = { canLower: boolean; canPause: boolean };

export function otherSoundChoice({ volume, pauses }: OtherSoundState, { canPause }: OtherSoundSupport): OtherSound {
  if (volume <= 0) return 'mute';
  if (volume < 100) return 'lower';
  return pauses && canPause ? 'pause' : 'keep';
}

export function otherSoundOptions({ canLower, canPause }: OtherSoundSupport): { value: OtherSound; label: string }[] {
  return [
    { value: 'keep', label: 'Play' },
    ...(canPause ? [{ value: 'pause' as const, label: 'Pause' }] : []),
    ...(canLower ? [{ value: 'lower' as const, label: 'Turn down' }] : []),
    { value: 'mute', label: 'Mute' },
  ];
}

export function otherSoundSettings(choice: OtherSound, current: OtherSoundState, lastLowered: number): OtherSoundState {
  switch (choice) {
    case 'keep': return { volume: 100, pauses: false };
    case 'pause': return { volume: 100, pauses: true };
    case 'lower': return { volume: lastLowered, pauses: current.volume < 100 && current.pauses };
    case 'mute': return { volume: 0, pauses: current.volume < 100 && current.pauses };
  }
}
