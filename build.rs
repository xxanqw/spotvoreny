#[path = "locales/compile.rs"]
mod localization;

fn main() {
    localization::compile();
    println!("cargo:rerun-if-changed=proto/mix.proto");
    println!("cargo:rerun-if-changed=proto/dj.proto");
    println!("cargo:rerun-if-changed=proto/playback.proto");
    println!("cargo:rerun-if-changed=proto/artist_facts.proto");
    println!("cargo:rerun-if-changed=proto/podcast.proto");
    println!("cargo:rerun-if-changed=proto/music_video.proto");
    protobuf_codegen::Codegen::new()
        .pure()
        .cargo_out_dir("wire")
        .include("proto")
        .inputs([
            "proto/mix.proto",
            "proto/dj.proto",
            "proto/playback.proto",
            "proto/artist_facts.proto",
            "proto/podcast.proto",
            "proto/music_video.proto",
        ])
        .run_from_script();
}
