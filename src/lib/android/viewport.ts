export type WidthClass = 'compact' | 'medium' | 'expanded';

export const WIDTH_CLASS_BREAKPOINTS = { medium: 600, expanded: 840 } as const;

export function widthClassForDp(widthDp: number): WidthClass {
	if (!Number.isFinite(widthDp) || widthDp < 0) return 'compact';
	if (widthDp < WIDTH_CLASS_BREAKPOINTS.medium) return 'compact';
	if (widthDp < WIDTH_CLASS_BREAKPOINTS.expanded) return 'medium';
	return 'expanded';
}

/** Android WebViews report CSS px ≈ dp. */
export type ViewportSnapshot = {
	widthDp: number;
	heightDp: number;
	widthClass: WidthClass;
};

export function snapshotForSize(widthDp: number, heightDp: number): ViewportSnapshot {
	return { widthDp, heightDp, widthClass: widthClassForDp(widthDp) };
}

export type ViewportListener = (snapshot: ViewportSnapshot) => void;

export type ViewportEventTarget = {
	addEventListener: (event: string, handler: () => void) => void;
	removeEventListener: (event: string, handler: () => void) => void;
};

export type AnimationFrameScope = {
	requestAnimationFrame: (cb: () => void) => number;
	cancelAnimationFrame: (id: number) => void;
};

function defaultEventTarget(): ViewportEventTarget | null {
	if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
		return window;
	}
	return null;
}

function defaultFrameScope(): AnimationFrameScope | null {
	if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
		return window;
	}
	return null;
}

export function trackViewport(
	getSize: () => { width: number; height: number },
	notify: ViewportListener,
	events: ViewportEventTarget | null = defaultEventTarget(),
	frames: AnimationFrameScope | null = defaultFrameScope(),
): () => void {
	let raf = 0;
	let disposed = false;
	const emit = () => {
		if (disposed) return;
		raf = 0;
		const { width, height } = getSize();
		notify(snapshotForSize(width, height));
	};
	const schedule = () => {
		if (disposed) return;
		if (raf !== 0 || !frames) return;
		raf = frames.requestAnimationFrame(emit);
	};
	emit();
	events?.addEventListener('resize', schedule);
	events?.addEventListener('orientationchange', schedule);
	return () => {
		disposed = true;
		if (raf !== 0) frames?.cancelAnimationFrame(raf);
		events?.removeEventListener('resize', schedule);
		events?.removeEventListener('orientationchange', schedule);
	};
}
