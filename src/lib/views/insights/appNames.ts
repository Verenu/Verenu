import type { InstalledApp } from '../../appMappings';
import { formatAppLabel } from '../home/helpers';

/** Only addresses that start like a reversed domain, so a name such as "paint.net" stays whole. */
const REVERSE_DOMAIN = /^(com|org|io|net|dev|app|me|md|co|sh|gg|tv|xyz|info|de|uk|fr|nl|se|ch|at|be|ca|au|jp|ru|it|es|pl|br|in|us|eu)(\.[\w-]+)+$/i;
/** Trailing parts that describe the build or platform and do not name the app. */
const NOT_A_NAME = /^(app|apps|desktop|client|main|linux|android|mobile|gtk|qt|devel|dev|beta|nightly|stable|canary|preview|github|gitlab)$/i;

/** "org.quickshell" as "Quickshell", or null when the ID holds no name to read. */
function nameFromId(id: string): string | null {
  // macOS IDs are the bundle's file name, as in "safari.app".
  const bundle = /^([^.]+)\.app$/i.exec(id)?.[1];
  if (!bundle && !REVERSE_DOMAIN.test(id)) return null;
  const word = bundle ?? id.split('.').slice(1).filter((part) => !NOT_A_NAME.test(part)).pop();
  return word ? word.replace(/[-_]+/g, ' ').replace(/\b\w/g, (letter) => letter.toUpperCase()) : null;
}

/** The installed app's name, or a readable one for an app that is not listed any more. */
export function insightsAppName(id: string, installed: InstalledApp[]): string {
  const label = formatAppLabel(id, installed);
  const notFound = label === formatAppLabel(id);
  return (notFound && nameFromId(id.trim())) || label;
}
