
mod enum_from;

use proc_macro::TokenStream;
use quote::quote;
use syn::{Data, DataStruct, DeriveInput, Error, Field, Fields, parse_macro_input};

#[proc_macro_derive(DerefMut)]
pub fn derive_deref_mut(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let ident = &input.ident;

    let Data::Struct(s) = input.data else {
        return Error::new_spanned(ident, format!("{ident} must be a newtype struct, therefore cannot be an enum or union"))
            .into_compile_error()
            .into();
    };

    let fields = s.fields;

    if fields.len() != 1 {
        return Error::new_spanned(ident, format!("{ident} must be a newtype struct, therefore it can only have one field"))
            .into_compile_error()
            .into();
    }

    let field = fields
        .into_iter()
        .next()
        .expect("`fields` has only one field, guranteed by above if check");

    let ty = field.ty;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    quote! {
        impl #impl_generics std::ops::Deref for #ident #ty_generics #where_clause {
            type Target = #ty;

            fn deref(&self) -> &Self::Target {
                &self.0
            }
        }

        impl #impl_generics std::ops::DerefMut for #ident #ty_generics #where_clause {
            fn deref_mut(&mut self) -> &mut Self::Target {
                &mut self.0
            }
        }
    }
    .into()
}

#[proc_macro_derive(From)]
pub fn derive_from(input: TokenStream) -> TokenStream {
    enum_from::derive_from(input)
}