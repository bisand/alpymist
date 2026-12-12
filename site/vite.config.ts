import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig({
	plugins: [
		sveltekit({
			// Every page is prerendered to plain HTML for GitHub Pages. The fallback
			// is what Pages serves for an address nothing was rendered at.
			adapter: adapter({ fallback: '404.html' }),
			prerender: {
				handleHttpError: 'fail',
				handleMissingId: 'fail'
			}
		})
	],
	server: {
		// The docs pages are read from the repository's own docs/, one level up,
		// so the site never carries a copy that can drift from them.
		fs: { allow: ['..'] }
	}
});
