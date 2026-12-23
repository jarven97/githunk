export function rewritePlaygroundPath(
  pathname: string,
): { redirect: string } | { upstreamPath: string; locale: "en" | "zh" } | null;

export const VALID_ASSET_KEY: RegExp;

export function decodeDownloadKey(pathname: string): string | null;

export function resolveR2ReleaseKey(assetUrl: string): string | null;

export function sanitizeDownloadFilename(filename: string, fallback: string): string;

export function isSafeRedirectUrl(rawUrl: string): boolean;
