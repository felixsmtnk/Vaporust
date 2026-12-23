// Messages of Steam that steam-vent-proto does not have, made with the pure Rust code generator: no
// protoc is needed. `src/steam_client/rpc.rs` includes the result.
fn main() {
    println!("cargo:rerun-if-changed=proto");
    protobuf_codegen::Codegen::new()
        .pure()
        .include("proto")
        .inputs(["cloudconfigstore", "storequery", "wishlist"].map(|name| format!("proto/service_{name}.proto")))
        .cargo_out_dir("rpc")
        .run_from_script();
}
