//! Prints the OpenAPI document. Used by `npm run contracts:generate`; not part of the server.

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    print!("{}", api::openapi_json()?);
    Ok(())
}
