export const CATEGORIES = [
  { value: 'long_ramble', label: 'Long ramble' },
  { value: 'self_correction', label: 'Self-correction' },
  { value: 'names_jargon', label: 'Names and jargon' },
  { value: 'list', label: 'List' },
  { value: 'spoken_command', label: 'Spoken command' },
  { value: 'instruction_like', label: 'Sounds like an instruction' },
] as const;

export const LEVELS = [
  { value: 'light', label: 'Light' },
  { value: 'medium', label: 'Medium' },
  { value: 'high', label: 'Strong' },
];

export const TONES = [
  { value: 'formal', label: 'Formal' },
  { value: 'casual', label: 'Casual' },
  { value: 'very_casual', label: 'Very casual' },
];

export interface BenchmarkLabel {
  verdict: 'good' | 'bad';
  expected: string | null;
  note: string | null;
  categories: string[];
  intensity: string | null;
  profile: string | null;
  split: string;
}

export interface BenchmarkCandidate {
  id: string;
  created_at: string;
  raw: string;
  output: string;
  intensity: string | null;
  profile: string | null;
  suggested: string[];
  label: BenchmarkLabel | null;
}

export interface BenchmarkPage {
  items: BenchmarkCandidate[];
  total: number;
  labelled: number;
  holdout: number;
}

export function categoryLabel(value: string): string {
  return CATEGORIES.find((category) => category.value === value)?.label ?? value;
}

/** Why a label cannot be saved yet, or an empty string. */
export function labelProblem(label: BenchmarkLabel, candidate: BenchmarkCandidate): string {
  if (label.verdict === 'bad' && !label.expected?.trim()) return 'Write what it should have said.';
  if (label.verdict === 'bad' && label.expected?.trim() === candidate.output.trim()) return 'This matches what Verenu wrote. Change it, or mark the cleanup as good.';
  if (!candidate.intensity && !label.intensity) return 'History did not keep the cleanup level. Choose the one this answer should follow.';
  if (!candidate.profile && !label.profile) return 'History did not keep the tone. Choose the one this answer should follow.';
  return '';
}

export function startingLabel(candidate: BenchmarkCandidate): BenchmarkLabel {
  return candidate.label
    ? { ...candidate.label, expected: candidate.label.expected ?? candidate.output }
    : { verdict: 'bad', expected: candidate.output, note: null, categories: [...candidate.suggested], intensity: null, profile: null, split: '' };
}
