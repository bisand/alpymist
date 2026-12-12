import { adrs } from '#lib/docs.ts';
import { chapters, grouped } from '#lib/manual.ts';
import { ORIGIN, REPO } from '#lib/site.ts';

export const prerender = true;

export function GET() {
	const manual = grouped(chapters)
		.map(
			(g) =>
				`### ${g.group}\n\n` +
				g.chapters.map((c) => `- [${c.title}](${ORIGIN}/manual/${c.slug}/): ${c.summary}`).join('\n')
		)
		.join('\n\n');
	const decisions = adrs
		.map((a) => `- [ADR ${a.number}: ${a.title}](${ORIGIN}/docs/adr/${a.slug}/)${a.status ? ` (${a.status})` : ''}`)
		.join('\n');
	const body = `# Alpymist

> A Linux distribution built on Alpine, with a curated Hyprland desktop on Wayland: configured once and kept in focus, secure by default, shipped only as signed packages. Its own apps are drawn with DeniseUI. Published by BogenTech AS.

- [Download](${ORIGIN}/download/): the installer image, or the signed package repository for an existing Alpine system
- [Manual](${ORIGIN}/manual/): installing Alpymist, finding your way around, and changing what can be changed
- [Decisions](${ORIGIN}/docs/): the architecture decision records behind how it is built
- [Building from source](${ORIGIN}/docs/building/)
- [Source code](${REPO})

## Manual

${manual}

## Decision records

${decisions}
`;
	return new Response(body, { headers: { 'content-type': 'text/plain; charset=utf-8' } });
}
