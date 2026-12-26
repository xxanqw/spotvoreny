fn main() {
    println!("cargo:rerun-if-changed=proto/mix.proto");
    println!("cargo:rerun-if-changed=proto/dj.proto");
    protobuf_codegen::Codegen::new()
        .pure()
        .cargo_out_dir("wire")
        .include("proto")
        .inputs(["proto/mix.proto", "proto/dj.proto"])
        .run_from_script();
}
