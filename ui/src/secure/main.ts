// The secure bundle's pages, picked by path; the control plane serves this
// same page at /, /setup, /claim, /signin, /home, /name and /add-node, over TLS only (src/ui.rs).
import { mount, type Component } from 'svelte';
import '../fonts.css';
import '../theme.css';
import AddNode from './AddNode.svelte';
import Claim from './Claim.svelte';
import Home from './Home.svelte';
import Name from './Name.svelte';
import Secure from './Secure.svelte';
import SignIn from './SignIn.svelte';

const PAGES: Record<string, Component> = { '/claim': Claim, '/signin': SignIn, '/home': Home, '/name': Name, '/add-node': AddNode };

const target = document.getElementById('app');
if (target) mount(PAGES[location.pathname] ?? Secure, { target });
