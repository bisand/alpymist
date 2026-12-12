import { adrs } from '#lib/docs.ts';
import { chapters } from '#lib/manual.ts';
import { ORIGIN, nav } from '#lib/site.ts';

export const prerender = true;

export function GET() {
	const paths = [
		...nav.map((n) => n.href),
		...chapters.map((c) => `/manual/${c.slug}/`),
		'/docs/building/',
		...adrs.map((a) => `/docs/adr/${a.slug}/`)
	];
	const body = `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${paths.map((path) => `\t<url><loc>${ORIGIN}${path}</loc></url>`).join('\n')}
</urlset>
`;
	return new Response(body, { headers: { 'content-type': 'application/xml' } });
}
