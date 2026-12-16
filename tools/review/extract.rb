require 'fileutils'
require 'rubygems/package'
ARGV.each do |file|
  package = Gem::Package.new(file)
  spec = package.spec
  abort "Unexpected gem #{file}" unless spec.full_name == File.basename(file, '.gem') &&
    spec.platform == Gem::Platform::RUBY && spec.extensions.empty?
  package.extract_files(File.expand_path("gems/#{spec.full_name}"))
  File.write("specifications/#{spec.full_name}.gemspec", spec.to_ruby_for_cache)
end
