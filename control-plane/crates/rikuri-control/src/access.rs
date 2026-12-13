//! Who may call each API route (B0.4; register EXEC-02, EXEC-05). Every route
//! the API serves is declared here, by its exact method and its path as the
//! router matched it, with the one level of access it needs. One check in
//! `http.rs` reads this table for every API request before any handler runs:
//! a route that is routed but not declared is refused, and a method a
//! declared path does not declare is refused, so a forgotten check never
//! leaves a route open (the previous node's re-cased path that returned the
//! LND admin key without credentials, 2026-08-23).
//!
//! The lookup takes the router's matched path, never the request's own
//! spelling: a path the router does not match exactly (other capitals, a
//! trailing slash, percent-encoding, dot segments) reaches no handler and no
//! entry here.
//! Record: docs/build-records/2026-12-10-b0-4-route-policy.md

/// The access a route needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Anyone who reached the node by its own name (the `Host` and, for a
    /// mutation, `Origin` checks still apply).
    Anyone,
    /// A signed-in owner; a mutation also needs the session's CSRF token.
    Owner,
    /// A peer on this machine's loopback, or a signed-in owner (the status
    /// route: the node's own checks read it without a session).
    LoopbackOrOwner,
    /// A signed-in owner with the CSRF token who re-entered the password for
    /// this exact action: a live step-up token bound to this method and path.
    OwnerSteppedUp,
}

/// One declared route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub method: &'static str,
    pub path: &'static str,
    pub access: Access,
}

const fn route(method: &'static str, path: &'static str, access: Access) -> Route {
    Route {
        method,
        path,
        access,
    }
}

/// Every API route, and who may call it.
pub const ROUTES: &[Route] = &[
    route("GET", "/api/setup", Access::Anyone),
    route("POST", "/api/claim", Access::Anyone),
    route("POST", "/api/session", Access::Anyone),
    route("GET", "/api/session", Access::Owner),
    route("DELETE", "/api/session", Access::Owner),
    route("POST", "/api/step-up", Access::Owner),
    route("PUT", "/api/owner/password", Access::OwnerSteppedUp),
    route("GET", "/api/status", Access::LoopbackOrOwner),
    route("GET", "/api/hub", Access::Owner),
    route("PUT", "/api/node/name", Access::Owner),
    route("GET", "/api/node/name/suggestion", Access::Owner),
    // Household task 3: adding a node (D31: the password confirmed to start).
    route("POST", "/api/household/join", Access::OwnerSteppedUp),
    route("GET", "/api/household/join", Access::Owner),
    route("POST", "/api/household/join/answer", Access::Owner),
    // Household task 4: the front door's page (P3).
    route("GET", "/api/household", Access::Owner),
    // Household task 4: the one-time sign-in tickets (P3, §10 question 7):
    // issued by the front door's host to a signed-in owner, exchanged at
    // the named node for its own session by whoever holds one.
    route("POST", "/api/household/ticket", Access::Owner),
    route("POST", "/api/session/ticket", Access::Anyone),
];

/// What the table says about one request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// Declared: the access it needs.
    Declared(Access),
    /// The path is declared, this method is not.
    MethodNotDeclared,
    /// The path is not declared at all.
    Undeclared,
}

/// The table's answer for `method` at the router's matched path `path`.
/// Exact comparison only: no case folding, no trimming.
pub fn lookup(method: &str, path: &str) -> Lookup {
    let mut path_declared = false;
    for r in ROUTES {
        if r.path == path {
            if r.method == method {
                return Lookup::Declared(r.access);
            }
            path_declared = true;
        }
    }
    if path_declared {
        Lookup::MethodNotDeclared
    } else {
        Lookup::Undeclared
    }
}

/// The methods declared at `path`, for a 405's `Allow` header.
pub fn methods_at(path: &str) -> Vec<&'static str> {
    ROUTES
        .iter()
        .filter(|r| r.path == path)
        .map(|r| r.method)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_declared_route_is_found_with_its_access() {
        for r in ROUTES {
            assert_eq!(
                lookup(r.method, r.path),
                Lookup::Declared(r.access),
                "{} {}",
                r.method,
                r.path
            );
        }
    }

    #[test]
    fn a_method_a_declared_path_does_not_declare_is_refused() {
        assert_eq!(lookup("POST", "/api/setup"), Lookup::MethodNotDeclared);
        assert_eq!(lookup("PUT", "/api/session"), Lookup::MethodNotDeclared);
        assert_eq!(
            lookup("GET", "/api/owner/password"),
            Lookup::MethodNotDeclared
        );
        assert_eq!(lookup("get", "/api/setup"), Lookup::MethodNotDeclared);
    }

    #[test]
    fn other_spellings_and_unknown_paths_are_undeclared() {
        for path in [
            "/api/nope",
            "/API/setup",
            "/api/Session",
            "/api/hub/",
            "/api/%68ub",
            "/api/x/../hub",
            "/api/./hub",
            "/api//hub",
            "api/hub",
            "/api/node/name/suggestion/",
            "/api/owner/PASSWORD",
            "",
            "/",
        ] {
            assert_eq!(lookup("GET", path), Lookup::Undeclared, "{path}");
            assert_eq!(lookup("PUT", path), Lookup::Undeclared, "{path}");
        }
    }

    #[test]
    fn the_allowed_methods_are_the_declared_ones() {
        assert_eq!(methods_at("/api/session"), ["POST", "GET", "DELETE"]);
        assert_eq!(methods_at("/api/setup"), ["GET"]);
        assert!(methods_at("/api/nope").is_empty());
    }

    #[test]
    fn the_table_declares_each_method_and_path_once() {
        for (i, a) in ROUTES.iter().enumerate() {
            for b in &ROUTES[i + 1..] {
                assert!(
                    !(a.method == b.method && a.path == b.path),
                    "{} {} twice",
                    a.method,
                    a.path
                );
            }
        }
    }
}
