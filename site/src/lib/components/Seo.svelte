<script lang="ts">
	import { page } from '$app/state';
	import { ORIGIN } from '#lib/site.ts';

	let { title, description }: { title: string; description: string } = $props();
	const url = $derived(`${ORIGIN}${page.url.pathname}`);
</script>

<svelte:head>
	<title>{title}</title>
	<meta name="description" content={description} />
	<link rel="canonical" href={url} />
	<meta property="og:type" content="website" />
	<meta property="og:site_name" content="Alpymist" />
	<meta property="og:title" content={title} />
	<meta property="og:description" content={description} />
	<meta property="og:url" content={url} />
	<meta property="og:image" content="{ORIGIN}/og.jpg" />
	<meta property="og:image:width" content="1200" />
	<meta property="og:image:height" content="630" />
	<meta property="og:image:alt" content="The Alpymist desktop: the menu over a mountain wallpaper" />
	<meta name="twitter:card" content="summary_large_image" />
</svelte:head>
