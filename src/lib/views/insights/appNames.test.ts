import { describe, expect, it } from 'vitest';
import { readableAppName } from './appNames';

const installed = [
  { exe: 'discord', name: 'Discord' },
  { exe: 't3code', name: 'T3 Code Nightly' },
  { exe: 'io.github.streetpea.chiaki4deck', name: 'chiaki-ng' },
];

describe('app names in Insights', () => {
  it('uses the installed name for dotted IDs', () => {
    expect(readableAppName('com.discordapp.Discord', installed)).toBe('Discord');
    expect(readableAppName('com.t3tools.T3code', installed)).toBe('T3 Code Nightly');
    expect(readableAppName('io.github.streetpea.Chiaki4deck', installed)).toBe('chiaki-ng');
    expect(readableAppName('discord', installed)).toBe('Discord');
  });

  it('reads a name from the ID of an app that is not installed', () => {
    for (const [id, name] of [
      ['org.quickshell', 'Quickshell'],
      ['io.github.streetpea.Chiaki4deck', 'Chiaki4deck'],
      ['com.spotify.Client', 'Spotify'],
      ['org.telegram.desktop', 'Telegram'],
      ['org.gnome.Ptyxis.Devel', 'Ptyxis'],
      ['com.example.photo-booth', 'Photo Booth'],
    ]) expect(readableAppName(id, []), id).toBe(name);
  });

  it('leaves names that are not reversed domains alone', () => {
    expect(readableAppName('paint.net.exe', [])).toBe('Paint.Net');
    expect(readableAppName('some_app.exe', [])).toBe('Some App');
    expect(readableAppName('safari.app', [])).toBe('Safari');
    expect(readableAppName('io.github.desktop', [])).toBe('Io.Github.Desktop');
  });
});
