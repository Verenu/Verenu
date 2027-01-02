export interface Point {
  x: number;
  y: number;
}

export interface Segment {
  p1: Point;
  c1: Point;
  c2: Point;
  p2: Point;
}

export function buildSegments(points: Point[], minY: number, maxY: number): Segment[] {
  const clampY = (value: number) => Math.max(minY, Math.min(maxY, value));
  const segments: Segment[] = [];
  for (let i = 0; i < points.length - 1; i++) {
    const p0 = points[i - 1] ?? points[i];
    const p1 = points[i];
    const p2 = points[i + 1];
    const p3 = points[i + 2] ?? p2;
    segments.push({
      p1,
      p2,
      c1: { x: p1.x + (p2.x - p0.x) / 6, y: clampY(p1.y + (p2.y - p0.y) / 6) },
      c2: { x: p2.x - (p3.x - p1.x) / 6, y: clampY(p2.y - (p3.y - p1.y) / 6) },
    });
  }
  return segments;
}

export function segmentsToPath(segments: Segment[]): string {
  if (segments.length === 0) return '';
  let path = `M ${segments[0].p1.x} ${segments[0].p1.y}`;
  for (const s of segments) {
    path += ` C ${s.c1.x} ${s.c1.y}, ${s.c2.x} ${s.c2.y}, ${s.p2.x} ${s.p2.y}`;
  }
  return path;
}
