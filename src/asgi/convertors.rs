use pyo3::exceptions::{PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{OnceLock, PoisonError, RwLock};

pub trait Convertor: Send + Sync {
    fn convert(&self, value: &str) -> Option<Box<dyn Any + Send>>;
    fn to_string(&self, value: &dyn Any) -> PyResult<String>;
}

pub struct IntConvertor;
pub struct FloatConvertor;
pub struct PathConvertor;
pub struct UUIDConvertor;
pub struct StringConvertor;

type ConvertorMap = BTreeMap<String, &'static dyn Convertor>;

static CONVERTORS: OnceLock<RwLock<ConvertorMap>> = OnceLock::new();

fn registry() -> &'static RwLock<ConvertorMap> {
    CONVERTORS.get_or_init(|| {
        let mut convertors = BTreeMap::new();
        convertors.insert("str".to_owned(), leak_convertor(Box::new(StringConvertor)));
        convertors.insert("path".to_owned(), leak_convertor(Box::new(PathConvertor)));
        convertors.insert("int".to_owned(), leak_convertor(Box::new(IntConvertor)));
        convertors.insert("float".to_owned(), leak_convertor(Box::new(FloatConvertor)));
        convertors.insert("uuid".to_owned(), leak_convertor(Box::new(UUIDConvertor)));
        RwLock::new(convertors)
    })
}

fn leak_convertor(convertor: Box<dyn Convertor>) -> &'static dyn Convertor {
    Box::leak(convertor)
}

fn expect_type<'a, T: 'static>(value: &'a dyn Any, expected: &str) -> PyResult<&'a T> {
    value
        .downcast_ref::<T>()
        .ok_or_else(|| PyTypeError::new_err(format!("convertor expected {expected} value")))
}

fn canonical_uuid(value: &str) -> Option<String> {
    if value.len() != 36 {
        return None;
    }

    for (index, byte) in value.bytes().enumerate() {
        let is_hyphen = matches!(index, 8 | 13 | 18 | 23);
        if is_hyphen {
            if byte != b'-' {
                return None;
            }
            continue;
        }

        if !byte.is_ascii_hexdigit() {
            return None;
        }
    }

    Some(value.to_ascii_lowercase())
}

impl Convertor for IntConvertor {
    fn convert(&self, value: &str) -> Option<Box<dyn Any + Send>> {
        value
            .parse::<i64>()
            .ok()
            .map(|parsed| Box::new(parsed) as Box<dyn Any + Send>)
    }

    fn to_string(&self, value: &dyn Any) -> PyResult<String> {
        let value = expect_type::<i64>(value, "i64")?;
        if *value < 0 {
            return Err(PyValueError::new_err("negative integers are not supported"));
        }
        Ok(value.to_string())
    }
}

impl Convertor for FloatConvertor {
    fn convert(&self, value: &str) -> Option<Box<dyn Any + Send>> {
        value
            .parse::<f64>()
            .ok()
            .map(|parsed| Box::new(parsed) as Box<dyn Any + Send>)
    }

    fn to_string(&self, value: &dyn Any) -> PyResult<String> {
        let value = *expect_type::<f64>(value, "f64")?;
        if value < 0.0 {
            return Err(PyValueError::new_err("negative floats are not supported"));
        }
        if value.is_nan() {
            return Err(PyValueError::new_err("NaN values are not supported"));
        }
        if value.is_infinite() {
            return Err(PyValueError::new_err("infinite values are not supported"));
        }
        Ok(format!("{value:.20}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned())
    }
}

impl Convertor for PathConvertor {
    fn convert(&self, value: &str) -> Option<Box<dyn Any + Send>> {
        Some(Box::new(value.to_owned()))
    }

    fn to_string(&self, value: &dyn Any) -> PyResult<String> {
        Ok(expect_type::<String>(value, "String")?.clone())
    }
}

impl Convertor for UUIDConvertor {
    fn convert(&self, value: &str) -> Option<Box<dyn Any + Send>> {
        canonical_uuid(value).map(|parsed| Box::new(parsed) as Box<dyn Any + Send>)
    }

    fn to_string(&self, value: &dyn Any) -> PyResult<String> {
        let value = expect_type::<String>(value, "String")?;
        canonical_uuid(value).ok_or_else(|| PyValueError::new_err("invalid UUID value"))
    }
}

impl Convertor for StringConvertor {
    fn convert(&self, value: &str) -> Option<Box<dyn Any + Send>> {
        if value.contains('/') {
            return None;
        }
        Some(Box::new(value.to_owned()))
    }

    fn to_string(&self, value: &dyn Any) -> PyResult<String> {
        let value = expect_type::<String>(value, "String")?;
        if value.contains('/') {
            return Err(PyValueError::new_err(
                "string values may not contain path separators",
            ));
        }
        Ok(value.clone())
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn register_convertor(name: &str, convertor: Box<dyn Convertor>) {
    let mut guard = registry().write().unwrap_or_else(PoisonError::into_inner);
    guard.insert(name.to_owned(), leak_convertor(convertor));
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn get_convertor(name: &str) -> Option<&dyn Convertor> {
    let guard = registry().read().unwrap_or_else(PoisonError::into_inner);
    guard.get(name).copied()
}

#[pyclass(name = "PathConvertor")]
pub struct PathConvertorPy;

#[pymethods]
impl PathConvertorPy {
    #[new]
    fn new() -> Self {
        let _ = registry();
        Self
    }

    fn convert(&self, value: &str) -> PyResult<String> {
        let convertor = PathConvertor;
        let value = convertor.convert(value).ok_or_else(|| {
            PyRuntimeError::new_err("path convertor failed to convert string value")
        })?;
        Ok(expect_type::<String>(value.as_ref(), "String")?.clone())
    }

    fn to_string(&self, value: &str) -> PyResult<String> {
        let convertor = PathConvertor;
        convertor.to_string(&value.to_owned())
    }

    fn __repr__(&self) -> &'static str {
        "PathConvertor()"
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let _ = registry();
    m.add_class::<PathConvertorPy>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyo3::exceptions::{PyTypeError, PyValueError};

    fn downcast_box<T: 'static>(value: Box<dyn Any + Send>) -> T {
        *value.downcast::<T>().expect("unexpected boxed type")
    }

    fn init_python() {
        Python::initialize();
    }

    #[test]
    fn int_convertor_parses_valid_integer() {
        let value = IntConvertor.convert("42").expect("integer should parse");
        assert_eq!(downcast_box::<i64>(value), 42);
    }

    #[test]
    fn int_convertor_rejects_invalid_integer() {
        assert!(IntConvertor.convert("forty-two").is_none());
    }

    #[test]
    fn int_convertor_accepts_negative_integer() {
        let value = IntConvertor
            .convert("-17")
            .expect("negative integer should parse");
        assert_eq!(downcast_box::<i64>(value), -17);
    }

    #[test]
    fn float_convertor_parses_valid_float() {
        let value = FloatConvertor
            .convert("3.1415")
            .expect("float should parse");
        let value = downcast_box::<f64>(value);
        assert!((value - 3.1415).abs() < f64::EPSILON);
    }

    #[test]
    fn float_convertor_rejects_invalid_float() {
        assert!(FloatConvertor.convert("pi").is_none());
    }

    #[test]
    fn float_convertor_accepts_scientific_notation() {
        let value = FloatConvertor
            .convert("1e3")
            .expect("scientific notation should parse");
        assert_eq!(downcast_box::<f64>(value), 1000.0);
    }

    #[test]
    fn uuid_convertor_accepts_valid_uuid() {
        let value = UUIDConvertor
            .convert("123e4567-e89b-12d3-a456-426614174000")
            .expect("uuid should validate");
        assert_eq!(
            downcast_box::<String>(value),
            "123e4567-e89b-12d3-a456-426614174000"
        );
    }

    #[test]
    fn uuid_convertor_rejects_invalid_uuid() {
        assert!(UUIDConvertor.convert("123e4567-e89b-12d3-a456").is_none());
        assert!(
            UUIDConvertor
                .convert("123e4567e89b12d3a456426614174000")
                .is_none()
        );
    }

    #[test]
    fn path_convertor_preserves_slashes() {
        let value = PathConvertor
            .convert("nested/path/segment")
            .expect("path convertor should accept slashes");
        assert_eq!(downcast_box::<String>(value), "nested/path/segment");
    }

    #[test]
    fn string_convertor_rejects_values_with_slashes() {
        assert!(StringConvertor.convert("nested/path").is_none());
    }

    #[test]
    fn registry_starts_with_builtin_convertors() {
        for name in ["str", "path", "int", "float", "uuid"] {
            assert!(get_convertor(name).is_some(), "missing convertor {name}");
        }
    }

    #[test]
    fn int_convertor_to_string_rejects_wrong_type() {
        init_python();
        let err = IntConvertor
            .to_string(&String::from("42"))
            .expect_err("wrong type should fail");
        Python::attach(|py| {
            assert!(err.is_instance_of::<PyTypeError>(py));
        });
        assert!(err.to_string().contains("convertor expected i64 value"));
    }

    #[test]
    fn int_convertor_to_string_rejects_negative_integer() {
        init_python();
        let err = IntConvertor
            .to_string(&-1_i64)
            .expect_err("negative integers should fail");
        Python::attach(|py| {
            assert!(err.is_instance_of::<PyValueError>(py));
        });
        assert!(
            err.to_string()
                .contains("negative integers are not supported")
        );
    }

    #[test]
    fn float_convertor_to_string_rejects_nan() {
        init_python();
        let err = FloatConvertor
            .to_string(&f64::NAN)
            .expect_err("NaN should fail");
        Python::attach(|py| {
            assert!(err.is_instance_of::<PyValueError>(py));
        });
        assert!(err.to_string().contains("NaN values are not supported"));
    }

    #[test]
    fn uuid_convertor_to_string_rejects_invalid_uuid() {
        init_python();
        let err = UUIDConvertor
            .to_string(&String::from("not-a-uuid"))
            .expect_err("invalid UUID should fail");
        Python::attach(|py| {
            assert!(err.is_instance_of::<PyValueError>(py));
        });
        assert!(err.to_string().contains("invalid UUID value"));
    }

    #[test]
    fn string_convertor_to_string_rejects_values_with_slashes() {
        init_python();
        let err = StringConvertor
            .to_string(&String::from("nested/path"))
            .expect_err("slashes should fail");
        Python::attach(|py| {
            assert!(err.is_instance_of::<PyValueError>(py));
        });
        assert!(
            err.to_string()
                .contains("string values may not contain path separators")
        );
    }

    struct ConstantConvertor;

    impl Convertor for ConstantConvertor {
        fn convert(&self, _value: &str) -> Option<Box<dyn Any + Send>> {
            Some(Box::new(String::from("custom")))
        }

        fn to_string(&self, value: &dyn Any) -> PyResult<String> {
            Ok(expect_type::<String>(value, "String")?.clone())
        }
    }

    #[test]
    fn register_convertor_replaces_existing_entry() {
        register_convertor("custom", Box::new(ConstantConvertor));
        let value = get_convertor("custom")
            .expect("custom convertor should be registered")
            .convert("ignored")
            .expect("custom convertor should return a value");
        assert_eq!(downcast_box::<String>(value), "custom");
    }

    #[test]
    fn python_register_adds_path_convertor_class() {
        Python::initialize();
        Python::attach(|py| {
            let module = PyModule::new(py, "convertors").expect("module should be created");
            register(&module).expect("register should succeed");
            assert!(module.getattr("PathConvertor").is_ok());
        });
    }
}
