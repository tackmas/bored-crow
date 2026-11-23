
#[macro_export]
macro_rules! impl_into_parts {
    ($cow_trait_name:ident, $struct:ty, $( $field:ident, $field_type:ty ),+) => {
        pub trait $cow_trait_name {
            fn into_parts(self) -> ($( $field_type ),+);
        }

        impl $cow_trait_name for $struct {
            fn into_parts(self) -> ($( $field_type ),+) {
                ($( self.$field ),+)
            }
        }
        impl $cow_trait_name for &$struct {
            fn into_parts(self) -> ($( $field_type ),+) {
                ($( self.$field.clone() ),+)
            }
        }
    };
}



#[macro_export]
macro_rules! unwrap_variant {
    ($self:expr, $variant:pat => $out:expr) => {
        match $self {
            $variant => $out,
            _ => panic!("Wrong enum variant"),
        }
    };
}
