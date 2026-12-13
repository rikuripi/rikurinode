// The secure bundle's pages, picked by path; the control plane serves this
// same page at /, /setup, /claim, /signin, /home, /name, /add-node, /household and /ticket, over TLS only (src/ui.rs).
import { mount, type Component } from 'svelte';
import '../fonts.css';
import '../theme.css';
import AddNode from './AddNode.svelte';
import Claim from './Claim.svelte';
import Home from './Home.svelte';
import Household from './Household.svelte';
import Name from './Name.svelte';
import Secure from './Secure.svelte';
import SignIn from './SignIn.svelte';
import Ticket from './Ticket.svelte';

const PAGES: Record<string, Component> = { '/claim': Claim, '/signin': SignIn, '/home': Home, '/name': Name, '/add-node': AddNode, '/household': Household, '/ticket': Ticket };

const target = document.getElementById('app');
if (target) mount(PAGES[location.pathname] ?? Secure, { target });
