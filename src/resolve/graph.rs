//! Checks on how declarations refer to each other: recursion, nesting depth and cycles
//! between namespaces.

use std::collections::{BTreeMap, BTreeSet};

use super::Resolver;
use crate::diagnostics::{Code, Diagnostic};
use crate::model::{
    Field, Origin, Schema, Type, TypeDef, TypeId, TypeKind, MAX_NAMESPACES_USED, MAX_NESTING,
};

impl<'a> Resolver<'a> {
    /// Reports a namespace whose declarations name types from too many others. The
    /// declaration that names one namespace too many is where the report points.
    pub(super) fn check_namespaces_used(&mut self, schema: &Schema) {
        let from_types = schema.types.iter().flat_map(|def| {
            let fields: Vec<&Field> = match &def.kind {
                TypeKind::Struct(fields) => fields.iter().collect(),
                TypeKind::Enum(_) => Vec::new(),
                TypeKind::Union(variants) => variants
                    .iter()
                    .flat_map(|variant| &variant.fields)
                    .collect(),
            };
            fields
                .into_iter()
                .map(move |field| (&def.namespace, &field.ty, def.origin))
        });
        let from_aliases = schema
            .aliases
            .iter()
            .map(|alias| (&alias.namespace, &alias.target, alias.origin));
        let from_messages = schema.messages.iter().flat_map(|message| {
            message
                .arguments
                .iter()
                .map(move |argument| (&message.namespace, &argument.ty, message.origin))
        });

        let mut used: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        let mut reported: BTreeSet<&str> = BTreeSet::new();
        for (namespace, ty, origin) in from_types.chain(from_aliases).chain(from_messages) {
            let Some(target) = named(ty) else {
                continue;
            };
            let other = schema.type_def(target).namespace.as_str();
            if other == namespace {
                continue;
            }
            let others = used.entry(namespace).or_default();
            others.insert(other);
            if others.len() > MAX_NAMESPACES_USED && reported.insert(namespace) {
                self.push(
                    Diagnostic::at(
                        Code::TooManyNamespaces,
                        origin.file,
                        origin.span,
                        format!(
                            "namespace `{namespace}` names types from more than {MAX_NAMESPACES_USED} other namespaces"
                        ),
                    )
                    .with_help("split the namespace, or gather the types it uses into fewer"),
                );
            }
        }
    }

    /// Reports types that contain themselves and types that nest too deep.
    pub(super) fn check_nesting(&mut self, schema: &Schema) {
        let shapes: Vec<Shape> = schema.types.iter().map(shape_of_def).collect();
        let adjacency: Vec<Vec<usize>> = shapes
            .iter()
            .map(|shape| {
                shape
                    .edges
                    .iter()
                    .map(|(TypeId(target), _)| *target)
                    .collect()
            })
            .collect();
        let traversal = traverse(&adjacency);

        for cycle in &traversal.cycles {
            let def = &schema.types[cycle[0]];
            let names: Vec<&str> = cycle
                .iter()
                .chain([&cycle[0]])
                .map(|member| schema.types[*member].name.as_str())
                .collect();
            self.push(
                Diagnostic::at(
                    Code::RecursiveType,
                    def.origin.file,
                    def.origin.span,
                    format!(
                        "type `{}` contains itself: {}",
                        def.name,
                        names.join(" -> ")
                    ),
                )
                .with_help("every type has a bounded size, so a type cannot contain itself"),
            );
        }
        if !traversal.cycles.is_empty() {
            return;
        }

        // What a type reaches comes before it in the order, so its depth is already known.
        let mut depth = vec![0u32; schema.types.len()];
        for id in &traversal.order {
            depth[*id] = shapes[*id].depth(&depth);
        }

        // Only the innermost type that goes over the limit is reported. Everything that
        // contains it is too deep for the same reason.
        let over = |shape: &Shape| {
            let inherited = shape
                .edges
                .iter()
                .any(|(TypeId(target), _)| depth[*target] > MAX_NESTING);
            shape.depth(&depth) > MAX_NESTING && !inherited
        };

        for (id, def) in schema.types.iter().enumerate() {
            if over(&shapes[id]) {
                self.push(Diagnostic::at(
                    Code::NestingTooDeep,
                    def.origin.file,
                    def.origin.span,
                    format!(
                        "type `{}` nests {} levels deep, and the most allowed is {MAX_NESTING}",
                        def.name, depth[id]
                    ),
                ));
            }
        }
        let uses = schema
            .aliases
            .iter()
            .map(|alias| (&alias.target, alias.origin, "type", &alias.name))
            .chain(schema.messages.iter().flat_map(|message| {
                message
                    .arguments
                    .iter()
                    .map(|argument| (&argument.ty, argument.origin, "argument", &argument.name))
            }));
        for (ty, origin, what, name) in uses {
            let mut shape = Shape::default();
            shape.add(ty, 0);
            if over(&shape) {
                self.push(Diagnostic::at(
                    Code::NestingTooDeep,
                    origin.file,
                    origin.span,
                    format!("{what} `{name}` nests more than {MAX_NESTING} levels deep"),
                ));
            }
        }
    }

    /// Reports namespaces whose types depend on each other in a cycle. Each namespace's types
    /// become one Luau module that requires the modules it names, and Luau modules cannot
    /// require each other.
    pub(super) fn check_namespaces(&mut self, schema: &Schema) {
        let namespaces = schema.namespaces();
        let index_of = |name: &str| namespaces.binary_search(&name).ok();

        // For each pair of namespaces, the first place the one names a type of the other.
        let mut uses: BTreeMap<(usize, usize), Origin> = BTreeMap::new();
        let mut record = |from: &str, ty: &Type, origin: Origin| {
            let mut shape = Shape::default();
            shape.add(ty, 0);
            for (id, _) in shape.edges {
                let to = &schema.type_def(id).namespace;
                if let (Some(from), Some(to)) = (index_of(from), index_of(to)) {
                    if from != to {
                        uses.entry((from, to)).or_insert(origin);
                    }
                }
            }
        };
        for def in &schema.types {
            let fields: Vec<&Field> = match &def.kind {
                TypeKind::Struct(fields) => fields.iter().collect(),
                TypeKind::Enum(_) => Vec::new(),
                TypeKind::Union(variants) => variants
                    .iter()
                    .flat_map(|variant| &variant.fields)
                    .collect(),
            };
            for field in fields {
                record(&def.namespace, &field.ty, field.origin);
            }
        }
        for alias in &schema.aliases {
            record(&alias.namespace, &alias.target, alias.origin);
        }

        let mut adjacency = vec![Vec::new(); namespaces.len()];
        for (from, to) in uses.keys() {
            adjacency[*from].push(*to);
        }
        for cycle in traverse(&adjacency).cycles {
            let names: Vec<&str> = cycle
                .iter()
                .chain([&cycle[0]])
                .map(|member| namespaces[*member])
                .collect();
            let next = cycle.get(1).copied().unwrap_or(cycle[0]);
            let origin = uses[&(cycle[0], next)];
            self.push(
                Diagnostic::at(
                    Code::NamespaceCycle,
                    origin.file,
                    origin.span,
                    format!(
                        "the types of these namespaces depend on each other: {}",
                        names.join(" -> ")
                    ),
                )
                .with_help("move the types they share into a namespace that depends on neither"),
            );
        }
    }
}

/// How a type or declaration nests: the levels it adds itself, the deepest run of arrays and
/// optionals that ends in a built-in type, and the named types it reaches with the number of
/// arrays and optionals on the way.
/// The declared type a type names, under any arrays and optionals.
fn named(ty: &Type) -> Option<TypeId> {
    match ty {
        Type::Named(id) => Some(*id),
        Type::Array { element, .. } => named(element),
        Type::Optional(inner) => named(inner),
        _ => None,
    }
}

#[derive(Default)]
struct Shape {
    own: u32,
    local: u32,
    edges: Vec<(TypeId, u32)>,
}

impl Shape {
    /// The levels this nests, given the depth of each declared type it reaches.
    fn depth(&self, depths: &[u32]) -> u32 {
        self.edges
            .iter()
            .map(|(TypeId(target), levels)| levels.saturating_add(depths[*target]))
            .fold(self.local, u32::max)
            .saturating_add(self.own)
    }

    fn add(&mut self, ty: &Type, levels: u32) {
        match ty {
            Type::Array { element, .. } => self.add(element, levels + 1),
            Type::Optional(inner) => self.add(inner, levels + 1),
            Type::Named(id) => self.edges.push((*id, levels)),
            _ => self.local = self.local.max(levels),
        }
    }
}

fn shape_of_def(def: &TypeDef) -> Shape {
    let mut shape = Shape::default();
    match &def.kind {
        TypeKind::Struct(fields) => {
            shape.own = 1;
            for field in fields {
                shape.add(&field.ty, 0);
            }
        }
        TypeKind::Enum(_) => {}
        TypeKind::Union(variants) => {
            shape.own = 1;
            for field in variants.iter().flat_map(|variant| &variant.fields) {
                shape.add(&field.ty, 0);
            }
        }
    }
    shape
}

struct Traversal {
    /// Every node, each after the nodes it reaches.
    order: Vec<usize>,
    /// The cycles found, each as the nodes on it in order, starting where it closes.
    cycles: Vec<Vec<usize>>,
}

/// Walks a graph depth first. The stack is explicit: a long chain of declarations is
/// something to report, not a reason to overflow the call stack.
fn traverse(adjacency: &[Vec<usize>]) -> Traversal {
    const NEW: u8 = 0;
    const OPEN: u8 = 1;
    const DONE: u8 = 2;

    let mut state = vec![NEW; adjacency.len()];
    let mut traversal = Traversal {
        order: Vec::with_capacity(adjacency.len()),
        cycles: Vec::new(),
    };
    for root in 0..adjacency.len() {
        if state[root] != NEW {
            continue;
        }
        state[root] = OPEN;
        let mut stack = vec![(root, 0usize)];
        while let Some(&(node, position)) = stack.last() {
            let Some(&target) = adjacency[node].get(position) else {
                state[node] = DONE;
                traversal.order.push(node);
                stack.pop();
                continue;
            };
            if let Some(top) = stack.last_mut() {
                top.1 += 1;
            }
            match state[target] {
                NEW => {
                    state[target] = OPEN;
                    stack.push((target, 0));
                }
                OPEN => traversal.cycles.push(
                    stack
                        .iter()
                        .map(|(member, _)| *member)
                        .skip_while(|member| *member != target)
                        .collect(),
                ),
                _ => {}
            }
        }
    }
    traversal
}
