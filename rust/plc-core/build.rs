fn main(){
 let protoc=protoc_bin_vendored::protoc_bin_path().expect("vendored protoc");
 std::env::set_var("PROTOC",protoc);
 println!("cargo:rerun-if-changed=proto/io.proto");
 tonic_build::configure().build_server(true).build_client(true).compile_protos(&["proto/io.proto"],&["proto"]).expect("compile I/O schema");
}
