use super::hooks::partial::HybridPartialSource;
use std::io::Write;
use std::sync::{Arc, OnceLock, Weak};

use liquid_engine::Parser;

#[allow(deprecated)]
use liquid_core::model::KString;
use liquid_core::{
    Expression, Language, ParseTag, Renderable, Result, Runtime, TagReflection, TagTokenIter,
};
use liquid_engine::model::{Object, Scalar, Value, ValueView};
use liquid_engine::partials::PartialSource;

#[derive(Clone)]
pub struct JekyllIncludeTag {
    pub source: Arc<HybridPartialSource>,
    pub parser: Arc<OnceLock<Weak<Parser>>>,
}

impl TagReflection for JekyllIncludeTag {
    fn tag(&self) -> &'static str {
        "include"
    }

    fn description(&self) -> &'static str {
        "Jekyll-compatible include tag supporting `{% include file.html key=value %}`"
    }
}

impl ParseTag for JekyllIncludeTag {
    fn parse(
        &self,
        mut arguments: TagTokenIter<'_>,
        _options: &Language,
    ) -> Result<Box<dyn Renderable>> {
        // 1. First token is the partial name (e.g., "sidebar.html" or a variable)
        let partial_name = arguments
            .expect_next("Partial name expected")?
            .expect_value()
            .into_result()?;

        // 2. Parse optional `key=value` pairs (e.g., `sidebar=page.sidebar title="Docs"`)
        let mut params: Vec<(String, Expression)> = Vec::new();
        while let Some(key_token) = arguments.next() {
            let key = key_token.as_str().to_string();

            let eq = arguments.expect_next("Expected '=' after parameter name")?;
            if eq.as_str() != "=" {
                return Err(liquid_core::Error::with_msg(format!(
                    "Expected '=' after '{}', found '{}'",
                    key,
                    eq.as_str()
                )));
            }

            let val_expr = arguments
                .expect_next("Expected value after '='")?
                .expect_value()
                .into_result()?;

            params.push((key, val_expr));
        }

        Ok(Box::new(JekyllIncludeRuntime {
            partial_name,
            params,
            source: Arc::clone(&self.source),
            parser: Arc::clone(&self.parser),
        }))
    }

    fn reflection(&self) -> &dyn TagReflection {
        self
    }
}

#[derive(Debug)]
struct JekyllIncludeRuntime {
    partial_name: Expression,
    params: Vec<(String, Expression)>,
    source: Arc<HybridPartialSource>,
    parser: Arc<OnceLock<Weak<Parser>>>,
}

impl Renderable for JekyllIncludeRuntime {
    fn render_to(&self, writer: &mut dyn Write, runtime: &dyn Runtime) -> Result<()> {
        // 1. Upgrade the Weak<Parser> reference
        let parser = self
            .parser
            .get()
            .and_then(|weak| weak.upgrade())
            .ok_or_else(|| liquid_core::Error::with_msg("Liquid parser has been dropped"))?;

        // 2. Resolve partial filename
        let name_val = self.partial_name.evaluate(runtime)?;
        let name_str = name_val.to_kstr();

        // 3. Load partial source from HybridPartialSource (JS loader or disk)
        let partial_src = self.source.try_get(&name_str.as_ref()).ok_or_else(|| {
            liquid_core::Error::with_msg(format!("Partial '{}' not found", name_str))
        })?;

        // 4. Evaluate `key=value` arguments into the `include` object
        let mut include_obj = Object::new();
        for (key, expr) in &self.params {
            let evaluated = expr.evaluate(runtime)?.into_owned();
            #[allow(deprecated)]
            include_obj.insert(KString::from_string(key.clone()), evaluated);
        }

        // 5. Pass the current variables and include parameters as template globals.
        let template = parser.parse(partial_src.as_ref())?;
        let mut globals = Object::new();
        for root in runtime.roots() {
            let name = root.to_string();
            #[allow(deprecated)]
            if let Some(value) = runtime.try_get(&[Scalar::new(name.clone())]) {
                globals.insert(KString::from_string(name), value.into_owned());
            }
        }
        #[allow(deprecated)]
        globals.insert(
            KString::from_string("include".to_owned()),
            Value::Object(include_obj),
        );

        template.render_to(writer, &globals)?;
        Ok(())
    }
}
