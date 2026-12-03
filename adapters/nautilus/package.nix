{ lib, buildGoModule, fetchFromGitHub }:
let revision = lib.removeSuffix "\n" (builtins.readFile ./REVISION);
in buildGoModule {
  pname = "factory-nautilus";
  version = builtins.substring 0 12 revision;
  src = fetchFromGitHub {
    owner = "gregorbednov";
    repo = "nautilus";
    rev = revision;
    hash = "sha256-G04m/NagIXuoOiw5gW1vLEDZFWlpvcUwzRAYNxNVPHo=";
  };
  vendorHash = "sha256-NsH4Rath/Y/EG8ZfP/F/X12ljfiibxetqNzZPrmTc3s=";
  postPatch = ''
    cp ${./runtime/initial.go} runtime/factory_initial.go
    mkdir factorybridge
    cp ${./main.go} factorybridge/main.go
    cp ${./main_test.go} factorybridge/main_test.go
  '';
  env.CGO_ENABLED = 1;
  buildPhase = ''
    runHook preBuild
    go build -trimpath -buildmode=c-shared -ldflags "-X main.revision=${revision}" -o libfactory_nautilus.so ./factorybridge
    runHook postBuild
  '';
  checkPhase = "go test ./factorybridge";
  installPhase = ''
    install -Dm755 libfactory_nautilus.so "$out/lib/libfactory_nautilus.so"
    bash ${./licenses.sh} "$out/share/licenses/factory-nautilus"
  '';
  meta.license = lib.licenses.asl20;
}
