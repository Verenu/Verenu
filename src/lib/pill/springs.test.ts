import { describe, expect, it } from 'vitest';
import { createSprings } from './springs';

const feels = { firm: [30, 1], soft: [18, 0.8] } as const;
const start = (name: 'firm' | 'soft') => {
  const field = createSprings(2, feels);
  field.near.fill(1e-9);
  field.aim(0, 100, name);
  return field;
};

describe('pill springs', () => {
  it.each(['firm', 'soft'] as const)('%s reaches its target and rests', (name) => {
    const field = createSprings(2, feels);
    field.aim(0, 100, name);
    let still = false;
    for (let i = 0; i < 90; i++) still = field.advance(1 / 60);
    expect(still).toBe(true);
    expect(field.position[0]).toBe(100);
  });

  it.each(['firm', 'soft'] as const)('%s lands in the same place whatever the frame rate', (name) => {
    const smooth = start(name);
    const late = start(name);
    for (let i = 0; i < 24; i++) smooth.advance(1 / 240);
    late.advance(0.1);
    expect(late.position[0]).toBeCloseTo(smooth.position[0], 6);
    expect(late.velocity[0]).toBeCloseTo(smooth.velocity[0], 4);
  });

  it('keeps its place and speed when the target changes mid flight', () => {
    const field = start('soft');
    for (let i = 0; i < 5; i++) field.advance(1 / 60);
    const [position, velocity] = [field.position[0], field.velocity[0]];
    field.aim(0, 0, 'firm');
    field.advance(1e-6);
    expect(field.position[0]).toBeCloseTo(position, 2);
    expect(field.velocity[0]).toBeCloseTo(velocity, 0);
  });

  it('does not count the voice as movement', () => {
    const field = createSprings(1, feels);
    field.ambient[0] = 1;
    field.aim(0, 5, 'firm');
    expect(field.advance(1 / 60)).toBe(true);
    expect(field.position[0]).toBeGreaterThan(0);
  });
});
