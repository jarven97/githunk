export function rewritePlaygroundPath(
  pathname: string,
): { redirect: string } | { upstreamPath: string; locale: "en" | "zh" } | null;

export const VALID_ASSET_KEY: RegExp;
