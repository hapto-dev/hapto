//! The places that a property is asked for in, as a scope and an element,
//! and the checks of Apple's base classes that a place is one that the
//! component has.

use hapto_params::{Kind, ParamDecl, ParamSet};
use objc2_audio_toolbox::{
    kAudioUnitErr_InvalidElement, kAudioUnitErr_InvalidParameter, kAudioUnitErr_InvalidProperty,
    kAudioUnitErr_InvalidScope, kAudioUnitScope_Global, kAudioUnitScope_Group,
    kAudioUnitScope_Input, kAudioUnitScope_Output, kAudioUnitScope_Part,
};

use crate::Plugin;
use crate::au::buses::has_input;
use crate::au::params;

/// A scope that the component has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    Global,
    Input,
    Output,
    Group,
    Part,
}

impl Scope {
    /// Returns the scope `scope`, or `InvalidScope` for one that the
    /// component doesn't have.
    pub(super) fn of(scope: u32) -> Result<Scope, i32> {
        [
            (kAudioUnitScope_Global, Scope::Global),
            (kAudioUnitScope_Input, Scope::Input),
            (kAudioUnitScope_Output, Scope::Output),
            (kAudioUnitScope_Group, Scope::Group),
            (kAudioUnitScope_Part, Scope::Part),
        ]
        .into_iter()
        .find(|&(code, _)| code == scope)
        .map(|(_, scope)| scope)
        .ok_or(kAudioUnitErr_InvalidScope)
    }

    /// How many elements the scope has in `P`'s component: one in the global
    /// and output scopes, one in the input scope for a plugin with inputs,
    /// and none in the group and part scopes.
    pub(super) fn elements<P: Plugin>(self) -> u32 {
        match self {
            Scope::Global | Scope::Output => 1,
            Scope::Input => u32::from(has_input::<P>()),
            Scope::Group | Scope::Part => 0,
        }
    }

    /// Checks that the scope has element `element`.
    fn check<P: Plugin>(self, element: u32) -> Result<(), i32> {
        if element < self.elements::<P>() {
            Ok(())
        } else {
            Err(kAudioUnitErr_InvalidElement)
        }
    }
}

/// The scope and element that a property is asked for in.
#[derive(Debug, Clone, Copy)]
pub(super) enum Place {
    /// The global scope's element.
    Global,
    /// The input bus, through the input scope or the global scope.
    Input,
    /// A bus: the input scope's element or the output scope's, which the
    /// global scope names too.
    Bus,
    /// The input scope's element or the output scope's.
    InputOrOutput,
    /// A parameter, which the element names, in the global scope.
    Parameter,
    /// A parameter that has a list of choices.
    Choice,
    /// A scope that the component has, with any element.
    AnyElement,
    /// Any scope and element.
    Anywhere,
}

/// When `GetPropertyInfo` calls a property writable. A set of a property that
/// is never writable is refused before its data is read.
#[derive(Debug, Clone, Copy)]
pub(super) enum Access {
    Never,
    Always,
    /// While the instance is uninitialized.
    Uninitialized,
}

/// Where a property is asked for, its size, and when a host may set it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shape {
    pub(super) place: Place,
    pub(super) size: usize,
    pub(super) access: Access,
}

/// Checks that `scope` and `element` name `place` in `P`'s component.
pub(super) fn check_place<P: Plugin>(
    set: &ParamSet,
    place: Place,
    scope: u32,
    element: u32,
) -> Result<(), i32> {
    // The scope must be in `allowed`. The element must exist in `counted_in`,
    // or in the scope itself when `counted_in` is `None`.
    let within = |allowed: &[Scope], counted_in: Option<Scope>| {
        let scope = Scope::of(scope)?;
        if !allowed.contains(&scope) {
            return Err(kAudioUnitErr_InvalidScope);
        }
        counted_in.unwrap_or(scope).check::<P>(element)
    };
    match place {
        Place::Global => within(&[Scope::Global], None),
        Place::Input => within(&[Scope::Input, Scope::Global], Some(Scope::Input)),
        Place::Bus => within(&[Scope::Input, Scope::Output, Scope::Global], None),
        Place::InputOrOutput => within(&[Scope::Input, Scope::Output], None),
        Place::Parameter => parameter(set, scope, element).map(drop),
        Place::Choice => match parameter(set, scope, element)?.kind {
            Kind::Choice(_) => Ok(()),
            _ => Err(kAudioUnitErr_InvalidProperty),
        },
        Place::AnyElement => Scope::of(scope).map(drop),
        Place::Anywhere => Ok(()),
    }
}

/// Returns the parameter that a parameter property's element names, in the
/// global scope.
pub(super) fn parameter(set: &ParamSet, scope: u32, element: u32) -> Result<&ParamDecl, i32> {
    if scope != kAudioUnitScope_Global {
        return Err(kAudioUnitErr_InvalidParameter);
    }
    params::param(set, element)
        .map(|(_, decl)| decl)
        .ok_or(kAudioUnitErr_InvalidParameter)
}
