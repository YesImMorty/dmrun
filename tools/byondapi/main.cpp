extern "C" int dmrun_extension_host(const char *library);
int main(int argc, char **argv) {
    return argc == 2 ? dmrun_extension_host(argv[1]) : 2;
}
